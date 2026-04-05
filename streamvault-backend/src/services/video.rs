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

fn validate_upload_params(
    file_size: i64,
    mime_type: &str,
    part_count: u32,
) -> Result<(), AppError> {
    if !ALLOWED_MIME_TYPES.contains(&mime_type) {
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
    Ok(())
}

fn rewrite_manifest(content: &str, presigned_urls: Vec<String>) -> Result<String, AppError> {
    let lines: Vec<&str> = content.lines().collect();

    let segment_indices: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
        .map(|(i, _)| i)
        .collect();

    if segment_indices.len() != presigned_urls.len() {
        return Err(AppError::Internal(
            "presigned URL count mismatch".to_string(),
        ));
    }

    let mut url_iter = presigned_urls.into_iter();
    let mut idx_iter = segment_indices.iter().peekable();

    let rewritten: Vec<String> = lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            if idx_iter.peek() == Some(&&i) {
                idx_iter.next();
                url_iter.next().unwrap()
            } else {
                line.to_string()
            }
        })
        .collect();

    Ok(rewritten.join("\n") + "\n")
}

pub async fn initiate_upload(
    db: &MySqlPool,
    s3: &S3Service,
    filename: String,
    file_size: i64,
    mime_type: String,
    part_count: u32,
) -> Result<(Video, String, Vec<String>), AppError> {
    validate_upload_params(file_size, &mime_type, part_count)?;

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

    let presigned_urls: Vec<String> =
        futures::future::try_join_all((1..=part_count).map(|part_number| {
            s3.presign_part_upload(&s3_raw_key, &upload_id, part_number as i32)
        }))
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

    // Build S3 keys for each segment line, then presign them all concurrently.
    let segment_keys: Vec<String> = content
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| format!("{hls_prefix}{line}"))
        .collect();

    let presigned: Vec<String> =
        futures::future::try_join_all(segment_keys.iter().map(|key| s3.presign_download(key)))
            .await?;

    rewrite_manifest(&content, presigned)
}

pub async fn abort_upload(
    db: &MySqlPool,
    s3: &S3Service,
    video_id: &str,
) -> Result<(), AppError> {
    let video = sqlx::query_as::<_, Video>("SELECT id, share_id, status, filename, s3_raw_key, s3_hls_key, upload_id FROM videos WHERE id = ?")
        .bind(video_id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)?;

    // Only abort if the upload is still in progress
    if !matches!(video.status, VideoStatus::Uploading) {
        return Ok(());
    }

    if let (Some(key), Some(upload_id)) = (video.s3_raw_key.as_deref(), video.upload_id.as_deref()) {
        s3.abort_multipart_upload(key, upload_id).await?;
    }

    sqlx::query("UPDATE videos SET status = 'cancelled', updated_at = NOW() WHERE id = ?")
        .bind(video_id)
        .execute(db)
        .await?;

    Ok(())
}

pub async fn complete_upload(
    db: &MySqlPool,
    s3: &S3Service,
    video_id: &str,
    upload_id: &str,
    parts: Vec<(i32, String)>,
) -> Result<(Video, bool), AppError> {
    // Fetch to validate the request (upload_id, s3_raw_key) and handle terminal states.
    let video = sqlx::query_as::<_, Video>("SELECT id, share_id, status, filename, s3_raw_key, s3_hls_key, upload_id FROM videos WHERE id = ?")
        .bind(video_id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)?;

    match video.status {
        VideoStatus::Processing | VideoStatus::Ready => return Ok((video, false)),
        VideoStatus::Failed | VideoStatus::Cancelled => {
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

    // Atomically claim the transition. Only the first caller to win this UPDATE proceeds;
    // a concurrent /complete call will see rows_affected = 0 and return early.
    let result =
        sqlx::query("UPDATE videos SET status = 'processing', updated_at = NOW() WHERE id = ? AND status = 'uploading'")
            .bind(video_id)
            .execute(db)
            .await?;

    if result.rows_affected() == 0 {
        // Another request already transitioned this video; re-fetch the current state.
        let current = sqlx::query_as::<_, Video>("SELECT id, share_id, status, filename, s3_raw_key, s3_hls_key, upload_id FROM videos WHERE id = ?")
            .bind(video_id)
            .fetch_one(db)
            .await?;
        return Ok((current, false));
    }

    s3.complete_multipart_upload(s3_raw_key, upload_id, parts)
        .await?;

    let updated_video = sqlx::query_as::<_, Video>("SELECT id, share_id, status, filename, s3_raw_key, s3_hls_key, upload_id FROM videos WHERE id = ?")
        .bind(video_id)
        .fetch_one(db)
        .await?;

    Ok((updated_video, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_params_pass() {
        assert!(validate_upload_params(100_000_000, "video/mp4", 20).is_ok());
    }

    #[test]
    fn all_allowed_mime_types_pass() {
        for mime in [
            "video/mp4",
            "video/webm",
            "video/quicktime",
            "video/x-msvideo",
            "video/x-matroska",
        ] {
            assert!(
                validate_upload_params(1, mime, 1).is_ok(),
                "{mime} should be allowed"
            );
        }
    }

    #[test]
    fn disallowed_mime_type_is_rejected() {
        assert!(validate_upload_params(1, "image/png", 1).is_err());
        assert!(validate_upload_params(1, "application/pdf", 1).is_err());
    }

    #[test]
    fn file_size_boundaries() {
        assert!(validate_upload_params(0, "video/mp4", 1).is_err());
        assert!(validate_upload_params(1, "video/mp4", 1).is_ok()); // minimum
        assert!(validate_upload_params(1_073_741_824, "video/mp4", 1).is_ok()); // exactly 1 GiB
        assert!(validate_upload_params(1_073_741_825, "video/mp4", 1).is_err());
        // 1 byte over
    }

    #[test]
    fn part_count_boundaries() {
        assert!(validate_upload_params(1, "video/mp4", 0).is_err());
        assert!(validate_upload_params(1, "video/mp4", 1).is_ok()); // minimum
        assert!(validate_upload_params(1, "video/mp4", 10_000).is_ok()); // maximum
        assert!(validate_upload_params(1, "video/mp4", 10_001).is_err()); // over
    }

    #[test]
    fn standard_manifest_rewrites_segment_lines_only() {
        let content = "#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:4.0,\nsegment000.ts\n#EXTINF:4.0,\nsegment001.ts\n#EXT-X-ENDLIST";
        let urls = vec![
            "https://s3/seg0?sig=abc".to_string(),
            "https://s3/seg1?sig=def".to_string(),
        ];
        let result = rewrite_manifest(content, urls).unwrap();
        assert!(result.contains("https://s3/seg0?sig=abc"));
        assert!(result.contains("https://s3/seg1?sig=def"));
        assert!(result.contains("#EXTM3U"));
        assert!(result.contains("#EXTINF:4.0,"));
        assert!(result.contains("#EXT-X-ENDLIST"));
        assert!(!result.contains("segment000.ts"));
        assert!(!result.contains("segment001.ts"));
    }

    #[test]
    fn manifest_with_no_segments_returns_unchanged() {
        let content = "#EXTM3U\n#EXT-X-ENDLIST";
        let result = rewrite_manifest(content, vec![]).unwrap();
        assert_eq!(result, format!("{content}\n"));
    }

    #[test]
    fn manifest_blank_lines_are_preserved() {
        let content = "#EXTM3U\n\nsegment000.ts\n\n#EXT-X-ENDLIST";
        let urls = vec!["https://s3/seg0".to_string()];
        let result = rewrite_manifest(content, urls).unwrap();
        // trailing \n produces one extra empty string from lines(), filter it out
        assert_eq!(result.trim_end_matches('\n').lines().filter(|l| l.is_empty()).count(), 2);
    }

    #[test]
    fn url_count_mismatch_returns_error() {
        let content = "#EXTM3U\nsegment000.ts\nsegment001.ts";
        let urls = vec!["https://s3/seg0".to_string()]; // only 1 URL for 2 segments
        assert!(rewrite_manifest(content, urls).is_err());
    }
}
