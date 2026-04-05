use std::time::Duration;

use aws_sdk_s3::{
    config::{Credentials, Region},
    presigning::PresigningConfig,
    primitives::ByteStream,
    types::{CompletedMultipartUpload, CompletedPart, Delete, ObjectIdentifier},
    Client,
};

use crate::{config::AppConfig, models::error::AppError};

const UPLOAD_PRESIGN_EXPIRY: Duration = Duration::from_secs(3600); // 1 hour
const DOWNLOAD_PRESIGN_EXPIRY: Duration = Duration::from_secs(21600); // 6 hours

#[derive(Clone)]
pub struct S3Service {
    client: Client,
    // Separate client for presigning: presigning is local math (no network call), it just
    // bakes the endpoint URL into the output URL string. Uses S3_PUBLIC_URL so presigned
    // URLs contain a hostname the browser can reach, not the internal Docker hostname.
    presign_client: Client,
    bucket: String,
}

impl S3Service {
    pub fn new(config: &AppConfig) -> Self {
        let creds = Credentials::new(
            &config.s3_access_key_id,
            &config.s3_secret_access_key,
            None,
            None,
            "static",
        );

        let internal_config = aws_sdk_s3::config::Builder::new()
            .endpoint_url(&config.s3_endpoint)
            .credentials_provider(creds.clone())
            .region(Region::new(config.s3_region.clone()))
            .force_path_style(true)
            .behavior_version_latest()
            .build();

        let presign_config = aws_sdk_s3::config::Builder::new()
            .endpoint_url(&config.s3_public_url)
            .credentials_provider(creds)
            .region(Region::new(config.s3_region.clone()))
            .force_path_style(true)
            .behavior_version_latest()
            .build();

        Self {
            client: Client::from_conf(internal_config),
            presign_client: Client::from_conf(presign_config),
            bucket: config.s3_bucket.clone(),
        }
    }

    // Initiates an S3 multipart upload and returns the upload ID.
    pub async fn create_multipart_upload(&self, key: &str) -> Result<String, AppError> {
        let output = self
            .client
            .create_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        output
            .upload_id
            .ok_or_else(|| AppError::S3("no upload_id returned".to_string()))
    }

    // Returns a presigned URL for uploading a single part.
    pub async fn presign_part_upload(
        &self,
        key: &str,
        upload_id: &str,
        part_number: i32,
    ) -> Result<String, AppError> {
        let presign_config = PresigningConfig::expires_in(UPLOAD_PRESIGN_EXPIRY)
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        let presigned = self
            .presign_client
            .upload_part()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .part_number(part_number)
            .presigned(presign_config)
            .await
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        Ok(presigned.uri().to_string())
    }

    // Completes a multipart upload. `parts` is a list of (part_number, etag) pairs.
    pub async fn complete_multipart_upload(
        &self,
        key: &str,
        upload_id: &str,
        parts: Vec<(i32, String)>,
    ) -> Result<(), AppError> {
        let completed_parts: Vec<CompletedPart> = parts
            .into_iter()
            .map(|(part_number, etag)| {
                CompletedPart::builder()
                    .part_number(part_number)
                    .e_tag(etag)
                    .build()
            })
            .collect();

        self.client
            .complete_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .multipart_upload(
                CompletedMultipartUpload::builder()
                    .set_parts(Some(completed_parts))
                    .build(),
            )
            .send()
            .await
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        Ok(())
    }

    // Returns a presigned URL for streaming/downloading an object.
    pub async fn presign_download(&self, key: &str) -> Result<String, AppError> {
        let presign_config = PresigningConfig::expires_in(DOWNLOAD_PRESIGN_EXPIRY)
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        let presigned = self
            .presign_client
            .get_object()
            .bucket(&self.bucket)
            .key(key)
            .presigned(presign_config)
            .await
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        Ok(presigned.uri().to_string())
    }

    // Deletes all objects whose key starts with `prefix`. Used to clean up
    // partial HLS segments on transcode failure.
    pub async fn delete_objects_with_prefix(&self, prefix: &str) -> Result<(), AppError> {
        let list = self
            .client
            .list_objects_v2()
            .bucket(&self.bucket)
            .prefix(prefix)
            .send()
            .await
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        let objects = list.contents();
        if objects.is_empty() {
            return Ok(());
        }

        let identifiers: Vec<ObjectIdentifier> = objects
            .iter()
            .filter_map(|obj| obj.key())
            .map(|k| {
                ObjectIdentifier::builder()
                    .key(k)
                    .build()
                    .map_err(|e| AppError::S3(format!("failed to build object identifier: {e}")))
            })
            .collect::<Result<Vec<_>, _>>()?;

        self.client
            .delete_objects()
            .bucket(&self.bucket)
            .delete(
                Delete::builder()
                    .set_objects(Some(identifiers))
                    .build()
                    .map_err(|e| AppError::S3(format!("{e:?}")))?,
            )
            .send()
            .await
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        Ok(())
    }

    // Aborts an in-progress multipart upload, discarding all uploaded parts.
    pub async fn abort_multipart_upload(
        &self,
        key: &str,
        upload_id: &str,
    ) -> Result<(), AppError> {
        self.client
            .abort_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .send()
            .await
            .map_err(|e| AppError::S3(format!("{e:?}")))?;
        Ok(())
    }

    // Downloads an S3 object to a local file path, streaming directly to disk
    // without buffering the full content in memory.
    pub async fn download_object(&self, key: &str, dest: &std::path::Path) -> Result<(), AppError> {
        let output = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        let mut file = tokio::fs::File::create(dest)
            .await
            .map_err(|e| AppError::S3(format!("failed to create file: {e}")))?;

        let mut reader = output.body.into_async_read();
        tokio::io::copy(&mut reader, &mut file)
            .await
            .map_err(|e| AppError::S3(format!("failed to stream file to disk: {e}")))?;

        Ok(())
    }

    // Downloads an S3 object and returns its contents as a UTF-8 string.
    pub async fn download_object_as_text(&self, key: &str) -> Result<String, AppError> {
        let output = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        let bytes = output
            .body
            .collect()
            .await
            .map_err(|e| AppError::S3(format!("failed to read body: {e}")))?
            .into_bytes();

        String::from_utf8(bytes.to_vec())
            .map_err(|e| AppError::S3(format!("object is not valid UTF-8: {e}")))
    }

    // Uploads a local file to S3 at the given key.
    // `content_type` is optional; when provided it is set as the object's Content-Type header.
    pub async fn upload_file(
        &self,
        src: &std::path::Path,
        key: &str,
        content_type: Option<&str>,
    ) -> Result<(), AppError> {
        let bytes = tokio::fs::read(src)
            .await
            .map_err(|e| AppError::S3(format!("failed to read file: {e}")))?;

        let mut req = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .body(ByteStream::from(bytes));

        if let Some(ct) = content_type {
            req = req.content_type(ct);
        }

        req.send()
            .await
            .map_err(|e| AppError::S3(format!("{e:?}")))?;

        Ok(())
    }
}
