use std::fmt;

use chrono::{DateTime, Utc};
use sqlx::FromRow;

#[derive(Debug, Clone, PartialEq)]
pub enum VideoStatus {
    Uploading,
    Processing,
    Ready,
    Failed,
}

impl fmt::Display for VideoStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Uploading => "uploading",
            Self::Processing => "processing",
            Self::Ready => "ready",
            Self::Failed => "failed",
        };
        write!(f, "{s}")
    }
}

impl TryFrom<String> for VideoStatus {
    type Error = String;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        match s.as_str() {
            "uploading" => Ok(Self::Uploading),
            "processing" => Ok(Self::Processing),
            "ready" => Ok(Self::Ready),
            "failed" => Ok(Self::Failed),
            other => Err(format!("unknown video status: {other}")),
        }
    }
}

/// Lightweight projection used for the video list endpoint.
#[derive(Debug, Clone, FromRow)]
pub struct VideoSummary {
    pub id: String,
    pub share_id: String,
    #[sqlx(try_from = "String")]
    pub status: VideoStatus,
    pub filename: Option<String>,
    pub created_at: DateTime<Utc>,
}

// Some fields (file_size, mime_type, created_at, updated_at) are fetched via SELECT *
// for completeness but are not yet exposed in API responses.
#[allow(dead_code)]
#[derive(Debug, Clone, FromRow)]
pub struct Video {
    pub id: String,
    pub share_id: String,
    #[sqlx(try_from = "String")]
    pub status: VideoStatus,
    pub filename: Option<String>,
    pub file_size: Option<i64>,
    pub mime_type: Option<String>,
    pub s3_raw_key: Option<String>,
    pub s3_hls_key: Option<String>,
    pub upload_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
