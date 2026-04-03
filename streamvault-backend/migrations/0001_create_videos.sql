CREATE TABLE videos (
    id          CHAR(36) PRIMARY KEY,
    share_id    VARCHAR(12) UNIQUE NOT NULL,
    status      VARCHAR(20) NOT NULL DEFAULT 'uploading',
    filename    VARCHAR(255),
    file_size   BIGINT,
    mime_type   VARCHAR(100),
    s3_raw_key  VARCHAR(500),
    s3_hls_key  VARCHAR(500),
    created_at  TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
    updated_at  TIMESTAMP DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP
);

CREATE INDEX idx_videos_share_id ON videos(share_id);
