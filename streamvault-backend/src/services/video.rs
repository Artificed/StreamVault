use sqlx::MySqlPool;

use crate::{
    models::{
        error::AppError,
        video::{Video, VideoStatus, VideoSummary},
    },
    services::s3::S3Service,
};

const ALLOWED_MIME_TYPES: &[&str] = &[
    "video/mp4",
    "video/webm",
    "video/quicktime",
    "video/x-msvideo",
    "video/x-matroska",
];

const MAX_FILE_SIZE: i64 = 1_073_741_824; // 1 GiB

pub async fn list_videos(db: &MySqlPool) -> Result<Vec<VideoSummary>, AppError> {
    let videos = sqlx::query_as::<_, VideoSummary>(
        "SELECT id, share_id, status, filename, created_at
         FROM videos
         WHERE status != 'uploading'
         ORDER BY created_at DESC
         LIMIT 50",
    )
    .fetch_all(db)
    .await?;
    Ok(videos)
}

pub async fn initiate_upload(
    db: &MySqlPool,
    s3: &S3Service,
    filename: String,
    file_size: i64,
    mime_type: String,
    part_count: u32,
) -> Result<(Video, String, Vec<String>), AppError> {
    if !ALLOWED_MIME_TYPES.contains(&mime_type.as_str()) {
        return Err(AppError::InvalidInput(format!(
            "unsupported mime type: {mime_type}"
        )));
    }
    if !(1..=MAX_FILE_SIZE).contains(&file_size) {
        return Err(AppError::InvalidInput(
            "file size must be between 1 byte and 1GB".to_string(),
        ));
    }
    if !(1..=10_000).contains(&part_count) {
        return Err(AppError::InvalidInput(
            "part_count must be between 1 and 10000".to_string(),
        ));
    }

    let video_id = uuid::Uuid::new_v4().to_string();
    let share_id = nanoid::nanoid!(10);
    let safe_name = std::path::Path::new(&filename)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "upload".to_string());
    let s3_raw_key = format!("videos/{video_id}/raw/{safe_name}");

    let upload_id = s3.create_multipart_upload(&s3_raw_key).await?;

    sqlx::query(
        "INSERT INTO videos (id, share_id, status, filename, file_size, mime_type, s3_raw_key, upload_id)
         VALUES (?, ?, 'uploading', ?, ?, ?, ?, ?)",
    )
    .bind(&video_id)
    .bind(&share_id)
    .bind(&filename)
    .bind(file_size)
    .bind(&mime_type)
    .bind(&s3_raw_key)
    .bind(&upload_id)
    .execute(db)
    .await?;

    let presigned_urls: Vec<String> = futures::future::try_join_all(
        (1..=part_count)
            .map(|part_number| s3.presign_part_upload(&s3_raw_key, &upload_id, part_number as i32)),
    )
    .await?;

    let video = sqlx::query_as::<_, Video>("SELECT id, share_id, status, filename, s3_raw_key, s3_hls_key, upload_id FROM videos WHERE id = ?")
        .bind(&video_id)
        .fetch_one(db)
        .await?;

    Ok((video, upload_id, presigned_urls))
}

pub async fn get_video_by_share_id(
    db: &MySqlPool,
    s3: &S3Service,
    share_id: &str,
    api_base_url: &str,
) -> Result<(Video, Option<String>), AppError> {
    let video = sqlx::query_as::<_, Video>("SELECT id, share_id, status, filename, s3_raw_key, s3_hls_key, upload_id FROM videos WHERE share_id = ?")
        .bind(share_id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)?;

    let streaming_url = match video.status {
        VideoStatus::Ready => {
            // Return the backend manifest proxy URL so hls.js gets presigned segment URLs.
            Some(format!("{api_base_url}/api/videos/{share_id}/manifest"))
        }
        VideoStatus::Processing => {
            let key = video
                .s3_raw_key
                .as_deref()
                .ok_or_else(|| AppError::Internal("missing s3_raw_key".to_string()))?;
            Some(s3.presign_download(key).await?)
        }
        _ => None,
    };

    Ok((video, streaming_url))
}

/// Downloads the HLS playlist from S3, rewrites each segment line with a
/// presigned URL, and returns the modified m3u8 content.
pub async fn get_hls_manifest(
    db: &MySqlPool,
    s3: &S3Service,
    share_id: &str,
) -> Result<String, AppError> {
    let video = sqlx::query_as::<_, Video>("SELECT id, share_id, status, filename, s3_raw_key, s3_hls_key, upload_id FROM videos WHERE share_id = ?")
        .bind(share_id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)?;

    if !matches!(video.status, VideoStatus::Ready) {
        return Err(AppError::InvalidInput("video is not ready".to_string()));
    }

    let hls_key = video
        .s3_hls_key
        .ok_or_else(|| AppError::Internal("missing s3_hls_key".to_string()))?;

    // Derive the HLS directory prefix from the key, e.g. "videos/{id}/hls/"
    let hls_prefix = hls_key
        .rsplitn(2, '/')
        .nth(1)
        .map(|p| format!("{p}/"))
        .ok_or_else(|| AppError::Internal("invalid hls_key format".to_string()))?;

    let content = s3.download_object_as_text(&hls_key).await?;

    let lines: Vec<&str> = content.lines().collect();

    // Collect indices and S3 keys for all segment lines (non-empty, non-directive).
    let segment_jobs: Vec<(usize, String)> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
        .map(|(i, line)| (i, format!("{hls_prefix}{line}")))
        .collect();

    // Presign all segments concurrently.
    let presigned: Vec<String> = futures::future::try_join_all(
        segment_jobs.iter().map(|(_, key)| s3.presign_download(key)),
    )
    .await?;

    // Reconstruct the manifest, substituting presigned URLs at segment positions.
    let mut url_iter = presigned.into_iter();
    let mut segment_indices = segment_jobs.iter().map(|(i, _)| *i).peekable();
    let rewritten: Vec<String> = lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            if segment_indices.peek() == Some(&i) {
                segment_indices.next();
                url_iter
                    .next()
                    .ok_or_else(|| AppError::Internal("presigned URL count mismatch".to_string()))
            } else {
                Ok(line.to_string())
            }
        })
        .collect::<Result<Vec<String>, AppError>>()?;

    Ok(rewritten.join("\n"))
}

pub async fn complete_upload(
    db: &MySqlPool,
    s3: &S3Service,
    video_id: &str,
    upload_id: &str,
    parts: Vec<(i32, String)>,
) -> Result<(Video, bool), AppError> {
    let video = sqlx::query_as::<_, Video>("SELECT id, share_id, status, filename, s3_raw_key, s3_hls_key, upload_id FROM videos WHERE id = ?")
        .bind(video_id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)?;

    match video.status {
        VideoStatus::Processing | VideoStatus::Ready => return Ok((video, false)),
        VideoStatus::Failed => {
            return Err(AppError::InvalidInput(
                "upload previously failed".to_string(),
            ))
        }
        VideoStatus::Uploading => {}
    }

    if video.upload_id.as_deref() != Some(upload_id) {
        return Err(AppError::InvalidInput("invalid upload_id".to_string()));
    }

    let s3_raw_key = video
        .s3_raw_key
        .as_deref()
        .ok_or_else(|| AppError::Internal("missing s3_raw_key on video record".to_string()))?;

    s3.complete_multipart_upload(s3_raw_key, upload_id, parts)
        .await?;

    sqlx::query("UPDATE videos SET status = 'processing', updated_at = NOW() WHERE id = ?")
        .bind(video_id)
        .execute(db)
        .await?;

    let updated_video = sqlx::query_as::<_, Video>("SELECT id, share_id, status, filename, s3_raw_key, s3_hls_key, upload_id FROM videos WHERE id = ?")
        .bind(video_id)
        .fetch_one(db)
        .await?;

    Ok((updated_video, true))
}
