use futures::StreamExt;
use sqlx::MySqlPool;
use tokio::process::Command;
use tokio::time::{timeout, Duration};

use crate::{models::error::AppError, services::s3::S3Service};

const FFMPEG_TIMEOUT: Duration = Duration::from_secs(600); // 10 minutes
const UPLOAD_CONCURRENCY: usize = 5;

pub async fn transcode_to_hls(
    db: MySqlPool,
    s3: S3Service,
    video_id: String,
    s3_raw_key: String,
) {
    if let Err(e) = run_transcode(&db, &s3, &video_id, &s3_raw_key).await {
        tracing::error!(video_id = %video_id, error = %e, "transcode task failed");
    }
}

async fn run_transcode(
    db: &MySqlPool,
    s3: &S3Service,
    video_id: &str,
    s3_raw_key: &str,
) -> Result<(), AppError> {
    let work_dir = std::env::temp_dir().join(video_id);
    tokio::fs::create_dir_all(&work_dir)
        .await
        .map_err(|e| AppError::Transcode(format!("failed to create work dir: {e}")))?;

    let local_raw_path = work_dir.join("input");
    s3.download_object(s3_raw_key, &local_raw_path).await?;

    let hls_dir = work_dir.join("hls");
    tokio::fs::create_dir_all(&hls_dir)
        .await
        .map_err(|e| AppError::Transcode(format!("failed to create hls dir: {e}")))?;

    let playlist_path = hls_dir.join("index.m3u8");
    let segment_pattern = hls_dir.join("segment%03d.ts");

    let ffmpeg_result = timeout(
        FFMPEG_TIMEOUT,
        Command::new("ffmpeg")
            .arg("-i").arg(&local_raw_path)
            .arg("-c:v").arg("libx264")
            .arg("-preset").arg("ultrafast")
            .arg("-c:a").arg("aac")
            .arg("-f").arg("hls")
            .arg("-hls_time").arg("4")
            .arg("-hls_playlist_type").arg("vod")
            .arg("-hls_segment_filename").arg(&segment_pattern)
            .arg(&playlist_path)
            .output(),
    )
    .await;

    let output = match ffmpeg_result {
        Err(_) => {
            tracing::error!(video_id = %video_id, "ffmpeg timed out");
            set_status_failed(db, video_id).await;
            cleanup_work_dir(&work_dir).await;
            return Err(AppError::Transcode("ffmpeg timed out".to_string()));
        }
        Ok(Err(e)) => {
            tracing::error!(video_id = %video_id, error = %e, "failed to spawn ffmpeg");
            set_status_failed(db, video_id).await;
            cleanup_work_dir(&work_dir).await;
            return Err(AppError::Transcode(format!("failed to spawn ffmpeg: {e}")));
        }
        Ok(Ok(output)) => output,
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        tracing::error!(video_id = %video_id, stderr = %stderr, "ffmpeg exited non-zero");
        set_status_failed(db, video_id).await;
        let _ = s3
            .delete_objects_with_prefix(&format!("videos/{video_id}/hls/"))
            .await;
        cleanup_work_dir(&work_dir).await;
        return Err(AppError::Transcode("ffmpeg exited non-zero".to_string()));
    }

    // Collect all HLS files then upload them concurrently
    let hls_s3_prefix = format!("videos/{video_id}/hls/");
    let mut entries = tokio::fs::read_dir(&hls_dir)
        .await
        .map_err(|e| AppError::Transcode(format!("failed to read hls dir: {e}")))?;

    let mut files: Vec<(std::path::PathBuf, String, Option<String>)> = Vec::new();
    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|e| AppError::Transcode(format!("hls dir entry error: {e}")))?
    {
        let fname = entry.file_name();
        let fname_str = fname.to_string_lossy().into_owned();
        let s3_key = format!("{hls_s3_prefix}{fname_str}");
        let content_type = hls_content_type(&fname_str).map(str::to_owned);
        files.push((entry.path(), s3_key, content_type));
    }

    futures::stream::iter(files)
        .map(|(path, key, ct)| {
            let s3 = s3.clone();
            async move { s3.upload_file(&path, &key, ct.as_deref()).await }
        })
        .buffer_unordered(UPLOAD_CONCURRENCY)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<(), _>>()?;

    let hls_key = format!("videos/{video_id}/hls/index.m3u8");
    sqlx::query(
        "UPDATE videos SET status = 'ready', s3_hls_key = ?, updated_at = NOW() WHERE id = ?",
    )
    .bind(&hls_key)
    .bind(video_id)
    .execute(db)
    .await?;

    tracing::info!(video_id = %video_id, "transcode complete, status -> ready");

    cleanup_work_dir(&work_dir).await;

    Ok(())
}

async fn set_status_failed(db: &MySqlPool, video_id: &str) {
    if let Err(e) =
        sqlx::query("UPDATE videos SET status = 'failed', updated_at = NOW() WHERE id = ?")
            .bind(video_id)
            .execute(db)
            .await
    {
        tracing::error!(video_id = %video_id, error = %e, "failed to set video status to failed");
    }
}

async fn cleanup_work_dir(path: &std::path::Path) {
    if let Err(e) = tokio::fs::remove_dir_all(path).await {
        tracing::warn!(path = %path.display(), error = %e, "failed to clean up work dir");
    }
}

// Maps HLS file extensions to their standard MIME types
// Returns `None` for unrecognised extensions so the Content-Type header is omitted
fn hls_content_type(filename: &str) -> Option<&'static str> {
    if filename.ends_with(".m3u8") {
        Some("application/vnd.apple.mpegurl")
    } else if filename.ends_with(".ts") {
        Some("video/MP2T")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m3u8_returns_correct_content_type() {
        assert_eq!(hls_content_type("index.m3u8"), Some("application/vnd.apple.mpegurl"));
    }

    #[test]
    fn ts_returns_correct_content_type() {
        assert_eq!(hls_content_type("segment000.ts"), Some("video/MP2T"));
    }

    #[test]
    fn unknown_extension_returns_none() {
        assert_eq!(hls_content_type("readme.txt"), None);
        assert_eq!(hls_content_type("file"), None);
    }

    #[test]
    fn ts_match_uses_ends_with_not_exact() {
        assert_eq!(hls_content_type("segment001.ts"), Some("video/MP2T"));
        assert_eq!(hls_content_type("segment999.ts"), Some("video/MP2T"));
    }
}
