use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
#[derive(serde::Deserialize, Default)]
pub struct AbortQuery {
    pub reason: Option<String>,
}
use serde::{Deserialize, Serialize};

use crate::{
    models::error::AppError,
    services::{transcode, video as video_service},
    AppState,
};

#[derive(Deserialize)]
pub struct InitiateUploadRequest {
    pub filename: String,
    pub file_size: i64,
    pub mime_type: String,
    pub part_count: u32,
}

#[derive(Serialize)]
pub struct InitiateUploadResponse {
    pub video_id: String,
    pub share_id: String,
    pub upload_id: String,
    pub presigned_urls: Vec<String>,
}

#[derive(Deserialize)]
pub struct CompleteUploadRequest {
    pub upload_id: String,
    pub parts: Vec<PartEtag>,
}

#[derive(Deserialize)]
pub struct PartEtag {
    pub part_number: i32,
    pub etag: String,
}

#[derive(Serialize)]
pub struct CompleteUploadResponse {
    pub video_id: String,
    pub share_id: String,
    pub status: String,
}

pub async fn initiate(
    State(state): State<AppState>,
    Json(body): Json<InitiateUploadRequest>,
) -> Result<impl IntoResponse, AppError> {
    let (video, upload_id, presigned_urls) = video_service::initiate_upload(
        &state.db,
        &state.s3,
        body.filename,
        body.file_size,
        body.mime_type,
        body.part_count,
    )
    .await?;

    tracing::info!(video_id = %video.id, "upload initiated");

    Ok((
        StatusCode::CREATED,
        Json(InitiateUploadResponse {
            video_id: video.id,
            share_id: video.share_id,
            upload_id,
            presigned_urls,
        }),
    ))
}

pub async fn abort(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    Query(query): Query<AbortQuery>,
) -> Result<impl IntoResponse, AppError> {
    let failed = query.reason.as_deref() == Some("failed");
    video_service::abort_upload(&state.db, &state.s3, &video_id, failed).await?;
    tracing::info!(video_id = %video_id, failed, "upload aborted");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn complete(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    Json(body): Json<CompleteUploadRequest>,
) -> Result<impl IntoResponse, AppError> {
    let parts: Vec<(i32, String)> = body
        .parts
        .into_iter()
        .map(|p| (p.part_number, p.etag))
        .collect();

    let (video, did_transition) = video_service::complete_upload(
        &state.db,
        &state.s3,
        &video_id,
        &body.upload_id,
        parts,
    )
    .await?;

    if did_transition {
        let s3_raw_key = video
            .s3_raw_key
            .clone()
            .ok_or_else(|| AppError::Internal("missing s3_raw_key".to_string()))?;

        let db = state.db.clone();
        let s3 = state.s3.clone();
        let vid_id = video.id.clone();

        tokio::spawn(async move {
            transcode::transcode_to_hls(db, s3, vid_id, s3_raw_key).await;
        });

        tracing::info!(video_id = %video.id, "transcode task spawned");
    }

    Ok((
        StatusCode::OK,
        Json(CompleteUploadResponse {
            video_id: video.id,
            share_id: video.share_id,
            status: video.status.to_string(),
        }),
    ))
}
