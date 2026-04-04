use axum::{
    extract::{Path, State},
    http::header,
    response::IntoResponse,
    Json,
};
use serde::Serialize;

use crate::{
    models::{error::AppError, video::VideoStatus},
    services::video as video_service,
    AppState,
};

#[derive(Serialize)]
pub struct VideoResponse {
    pub video_id: String,
    pub share_id: String,
    pub status: String,
    pub filename: Option<String>,
    pub streaming_url: Option<String>,
}

pub async fn get_video(
    State(state): State<AppState>,
    Path(share_id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let (video, streaming_url) = video_service::get_video_by_share_id(
        &state.db,
        &state.s3,
        &share_id,
        &state.config.api_base_url,
    )
    .await?;

    let status = match video.status {
        VideoStatus::Uploading => "uploading",
        VideoStatus::Processing => "processing",
        VideoStatus::Ready => "ready",
        VideoStatus::Failed => "failed",
    };

    Ok(Json(VideoResponse {
        video_id: video.id,
        share_id: video.share_id,
        status: status.to_string(),
        filename: video.filename,
        streaming_url,
    }))
}

pub async fn get_manifest(
    State(state): State<AppState>,
    Path(share_id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let content = video_service::get_hls_manifest(&state.db, &state.s3, &share_id).await?;

    Ok((
        [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")],
        content,
    ))
}
