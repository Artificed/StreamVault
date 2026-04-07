use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("not found")]
    NotFound,

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("s3 error: {0}")]
    S3(String),

    #[error("transcode error: {0}")]
    Transcode(String),

    #[error("internal error: {0}")]
    Internal(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, client_message) = match &self {
            AppError::NotFound => (StatusCode::NOT_FOUND, "not found".to_string()),
            AppError::InvalidInput(msg) => (StatusCode::BAD_REQUEST, msg.clone()),
            AppError::Database(e) => {
                tracing::error!(error = %e, "database error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal server error".to_string(),
                )
            }
            AppError::S3(e) => {
                tracing::error!(error = %e, "s3 error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal server error".to_string(),
                )
            }
            AppError::Transcode(e) => {
                tracing::error!(error = %e, "transcode error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "transcode failed".to_string(),
                )
            }
            AppError::Internal(e) => {
                tracing::error!(error = %e, "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal server error".to_string(),
                )
            }
        };

        (status, Json(json!({ "error": client_message }))).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;

    async fn body_json(res: axum::response::Response) -> serde_json::Value {
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn not_found_returns_404() {
        let res = AppError::NotFound.into_response();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let body = body_json(res).await;
        assert_eq!(body["error"], "not found");
    }

    #[tokio::test]
    async fn invalid_input_returns_400_with_message() {
        let res = AppError::InvalidInput("bad mime type".to_string()).into_response();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let body = body_json(res).await;
        assert_eq!(body["error"], "bad mime type");
    }

    #[tokio::test]
    async fn database_error_returns_500_without_leaking_details() {
        let db_err = sqlx::Error::RowNotFound;
        let res = AppError::Database(db_err).into_response();
        assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = body_json(res).await;
        assert_eq!(body["error"], "internal server error");
        let body_str = body.to_string();
        assert!(!body_str.contains("RowNotFound"));
    }

    #[tokio::test]
    async fn s3_error_returns_500_without_leaking_details() {
        let res = AppError::S3("AccessDenied on bucket streamvault".to_string()).into_response();
        assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = body_json(res).await;
        assert_eq!(body["error"], "internal server error");
        let body_str = body.to_string();
        assert!(!body_str.contains("AccessDenied"));
    }

    #[tokio::test]
    async fn transcode_error_returns_500_with_generic_message() {
        let res = AppError::Transcode("ffmpeg exited non-zero".to_string()).into_response();
        assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = body_json(res).await;
        assert_eq!(body["error"], "transcode failed");
        let body_str = body.to_string();
        assert!(!body_str.contains("ffmpeg"));
    }
}
