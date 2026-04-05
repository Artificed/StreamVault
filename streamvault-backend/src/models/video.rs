use std::fmt;

use chrono::{DateTime, Utc};
use sqlx::FromRow;

#[derive(Debug, Clone, PartialEq)]
pub enum VideoStatus {
    Uploading,
    Processing,
    Ready,
    Failed,
    Cancelled,
}

impl fmt::Display for VideoStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Uploading => "uploading",
            Self::Processing => "processing",
            Self::Ready => "ready",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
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
            "cancelled" => Ok(Self::Cancelled),
            other => Err(format!("unknown video status: {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_status_display_produces_lowercase_strings() {
        assert_eq!(VideoStatus::Uploading.to_string(), "uploading");
        assert_eq!(VideoStatus::Processing.to_string(), "processing");
        assert_eq!(VideoStatus::Ready.to_string(), "ready");
        assert_eq!(VideoStatus::Failed.to_string(), "failed");
        assert_eq!(VideoStatus::Cancelled.to_string(), "cancelled");
    }

    #[test]
    fn video_status_round_trip_all_variants() {
        for status in [
            VideoStatus::Uploading,
            VideoStatus::Processing,
            VideoStatus::Ready,
            VideoStatus::Failed,
            VideoStatus::Cancelled,
        ] {
            let s = status.to_string();
            let parsed = VideoStatus::try_from(s).expect("round-trip should succeed");
            assert_eq!(parsed, status);
        }
    }

    #[test]
    fn video_status_rejects_unknown_string() {
        assert!(VideoStatus::try_from("garbage".to_string()).is_err());
        assert!(VideoStatus::try_from("".to_string()).is_err());
    }

    #[test]
    fn video_status_is_case_sensitive() {
        assert!(VideoStatus::try_from("Ready".to_string()).is_err());
        assert!(VideoStatus::try_from("UPLOADING".to_string()).is_err());
        assert!(VideoStatus::try_from("Processing".to_string()).is_err());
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

#[derive(Debug, Clone, FromRow)]
pub struct Video {
    pub id: String,
    pub share_id: String,
    #[sqlx(try_from = "String")]
    pub status: VideoStatus,
    pub filename: Option<String>,
    pub s3_raw_key: Option<String>,
    pub s3_hls_key: Option<String>,
    pub upload_id: Option<String>,
}
