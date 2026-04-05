//! Integration tests for the StreamVault API.
//!
//! Prerequisites: MySQL and MinIO must be running.
//! docker compose -f docker-compose.dev.yml up -d mysql minio minio-init

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::mysql::MySqlPoolOptions;
use streamvault_backend::{build_router, config::AppConfig, services::s3::S3Service, AppState};
use tower::ServiceExt;

fn test_config() -> AppConfig {
    AppConfig {
        database_url: "mysql://root:password@localhost:3306/streamvault".to_string(),
        server_port: 8080,
        api_base_url: "http://localhost:8080".to_string(),
        s3_endpoint: "http://localhost:9000".to_string(),
        s3_public_url: "http://localhost:9000".to_string(),
        s3_bucket: "streamvault".to_string(),
        s3_region: "us-east-1".to_string(),
        s3_access_key_id: "minioadmin".to_string(),
        s3_secret_access_key: "minioadmin".to_string(),
        cors_origin: "http://localhost".to_string(),
        db_pool_size: 2,
    }
}

async fn build_test_app() -> (axum::Router, sqlx::MySqlPool, S3Service) {
    let config = test_config();

    let db = MySqlPoolOptions::new()
        .max_connections(2)
        .connect(&config.database_url)
        .await
        .expect("failed to connect to test database");

    sqlx::migrate!("./migrations")
        .run(&db)
        .await
        .expect("migrations failed");

    let s3 = S3Service::new(&config);
    let state = AppState {
        db: db.clone(),
        s3: s3.clone(),
        config,
    };
    let router = build_router(state);
    (router, db, s3)
}

async fn response_json(body: axum::body::Body) -> Value {
    let bytes = body.collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

async fn cleanup(db: &sqlx::MySqlPool, s3: &streamvault_backend::services::s3::S3Service, video_id: &str) {
    s3.delete_objects_with_prefix(&format!("videos/{video_id}/")).await.ok();
    sqlx::query("DELETE FROM videos WHERE id = ?")
        .bind(video_id)
        .execute(db)
        .await
        .ok();
}

#[tokio::test]
async fn health_check_returns_ok() {
    let (app, _db, _s3) = build_test_app().await;
    let res = app
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn initiate_upload_happy_path() {
    let (app, db, s3) = build_test_app().await;
    let body = json!({
        "filename": "test.mp4",
        "file_size": 10_000_000,
        "mime_type": "video/mp4",
        "part_count": 2
    });

    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/uploads/initiate")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::CREATED);
    let json = response_json(res.into_body()).await;
    let video_id = json["video_id"].as_str().unwrap().to_string();

    assert!(!video_id.is_empty());
    assert!(!json["share_id"].as_str().unwrap().is_empty());
    assert!(!json["upload_id"].as_str().unwrap().is_empty());
    assert_eq!(json["presigned_urls"].as_array().unwrap().len(), 2);

    cleanup(&db, &s3, &video_id).await;
}

#[tokio::test]
async fn initiate_upload_rejects_invalid_mime_type() {
    let (app, _db, _s3) = build_test_app().await;
    let body = json!({
        "filename": "photo.png",
        "file_size": 1_000,
        "mime_type": "image/png",
        "part_count": 1
    });

    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/uploads/initiate")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn initiate_upload_rejects_oversized_file() {
    let (app, _db, _s3) = build_test_app().await;
    let body = json!({
        "filename": "huge.mp4",
        "file_size": 2_000_000_000i64,
        "mime_type": "video/mp4",
        "part_count": 400
    });

    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/uploads/initiate")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn initiate_upload_rejects_zero_part_count() {
    let (app, _db, _s3) = build_test_app().await;
    let body = json!({
        "filename": "test.mp4",
        "file_size": 1_000,
        "mime_type": "video/mp4",
        "part_count": 0
    });

    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/uploads/initiate")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn list_videos_excludes_uploading_status() {
    let (app, db, s3) = build_test_app().await;

    let body = json!({
        "filename": "test.mp4",
        "file_size": 5_000_000,
        "mime_type": "video/mp4",
        "part_count": 1
    });
    let init_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/uploads/initiate")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let init_json = response_json(init_res.into_body()).await;
    let video_id = init_json["video_id"].as_str().unwrap().to_string();
    let share_id = init_json["share_id"].as_str().unwrap().to_string();

    let list_res = app
        .oneshot(
            Request::builder()
                .uri("/api/videos")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_res.status(), StatusCode::OK);
    let videos = response_json(list_res.into_body()).await;
    let ids: Vec<&str> = videos
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["share_id"].as_str())
        .collect();
    assert!(!ids.contains(&share_id.as_str()));

    cleanup(&db, &s3, &video_id).await;
}

#[tokio::test]
async fn get_video_returns_404_for_unknown_share_id() {
    let (app, _db, _s3) = build_test_app().await;
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/videos/nonexistent00")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn complete_upload_transitions_status_to_processing() {
    let (app, db, s3) = build_test_app().await;

    let init_body = json!({
        "filename": "tiny.mp4",
        "file_size": 100,
        "mime_type": "video/mp4",
        "part_count": 1
    });
    let init_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/uploads/initiate")
                .header("content-type", "application/json")
                .body(Body::from(init_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(init_res.status(), StatusCode::CREATED);
    let init_json = response_json(init_res.into_body()).await;
    let video_id = init_json["video_id"].as_str().unwrap().to_string();
    let upload_id = init_json["upload_id"].as_str().unwrap().to_string();
    let presigned_url = init_json["presigned_urls"][0].as_str().unwrap().to_string();

    let data = vec![0u8; 100];
    let client = reqwest::Client::new();
    let put_res = client
        .put(&presigned_url)
        .body(data)
        .send()
        .await
        .expect("failed to PUT to presigned URL");
    assert!(
        put_res.status().is_success(),
        "S3 PUT failed: {}",
        put_res.status()
    );
    let etag = put_res
        .headers()
        .get("ETag")
        .unwrap()
        .to_str()
        .unwrap()
        .replace('"', "");

    let complete_body = json!({
        "upload_id": upload_id,
        "parts": [{ "part_number": 1, "etag": etag }]
    });
    let complete_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/uploads/{video_id}/complete"))
                .header("content-type", "application/json")
                .body(Body::from(complete_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(complete_res.status(), StatusCode::OK);
    let complete_json = response_json(complete_res.into_body()).await;
    assert_eq!(complete_json["status"], "processing");

    let get_res = app
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/videos/{}",
                    complete_json["share_id"].as_str().unwrap()
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let get_json = response_json(get_res.into_body()).await;
    assert_eq!(get_json["status"], "processing");
    assert!(get_json["streaming_url"].as_str().is_some());

    cleanup(&db, &s3, &video_id).await;
}

#[tokio::test]
async fn complete_upload_is_idempotent() {
    let (app, db, s3) = build_test_app().await;

    let init_json = response_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/uploads/initiate")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "filename": "tiny.mp4",
                            "file_size": 100,
                            "mime_type": "video/mp4",
                            "part_count": 1
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap()
            .into_body(),
    )
    .await;

    let video_id = init_json["video_id"].as_str().unwrap().to_string();
    let upload_id = init_json["upload_id"].as_str().unwrap().to_string();
    let presigned_url = init_json["presigned_urls"][0].as_str().unwrap().to_string();

    let client = reqwest::Client::new();
    let put_res = client
        .put(&presigned_url)
        .body(vec![0u8; 100])
        .send()
        .await
        .unwrap();
    let etag = put_res
        .headers()
        .get("ETag")
        .unwrap()
        .to_str()
        .unwrap()
        .replace('"', "");

    let complete_body = json!({
        "upload_id": upload_id,
        "parts": [{ "part_number": 1, "etag": etag }]
    });

    let res1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/uploads/{video_id}/complete"))
                .header("content-type", "application/json")
                .body(Body::from(complete_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res1.status(), StatusCode::OK);

    let res2 = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/uploads/{video_id}/complete"))
                .header("content-type", "application/json")
                .body(Body::from(complete_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::OK);

    cleanup(&db, &s3, &video_id).await;
}

#[tokio::test]
async fn abort_upload_returns_204_and_sets_status_cancelled() {
    let (app, db, s3) = build_test_app().await;

    let init_json = response_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/uploads/initiate")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "filename": "test.mp4",
                            "file_size": 5_000_000,
                            "mime_type": "video/mp4",
                            "part_count": 1
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap()
            .into_body(),
    )
    .await;

    let video_id = init_json["video_id"].as_str().unwrap().to_string();
    let share_id = init_json["share_id"].as_str().unwrap().to_string();

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/uploads/{video_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let get_res = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/videos/{share_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let get_json = response_json(get_res.into_body()).await;
    assert_eq!(get_json["status"], "cancelled");

    cleanup(&db, &s3, &video_id).await;
}

#[tokio::test]
async fn abort_upload_with_reason_failed_sets_status_failed() {
    let (app, db, s3) = build_test_app().await;

    let init_json = response_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/uploads/initiate")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "filename": "test.mp4",
                            "file_size": 5_000_000,
                            "mime_type": "video/mp4",
                            "part_count": 1
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap()
            .into_body(),
    )
    .await;

    let video_id = init_json["video_id"].as_str().unwrap().to_string();
    let share_id = init_json["share_id"].as_str().unwrap().to_string();

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/uploads/{video_id}?reason=failed"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let get_res = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/videos/{share_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let get_json = response_json(get_res.into_body()).await;
    assert_eq!(get_json["status"], "failed");

    cleanup(&db, &s3, &video_id).await;
}

#[tokio::test]
async fn abort_upload_returns_404_for_unknown_id() {
    let (app, _db, _s3) = build_test_app().await;

    let res = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/uploads/nonexistent-id")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn abort_upload_is_noop_when_already_processing() {
    let (app, db, s3) = build_test_app().await;

    let init_json = response_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/uploads/initiate")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "filename": "test.mp4",
                            "file_size": 5_000_000,
                            "mime_type": "video/mp4",
                            "part_count": 1
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap()
            .into_body(),
    )
    .await;

    let video_id = init_json["video_id"].as_str().unwrap().to_string();

    sqlx::query("UPDATE videos SET status = 'processing' WHERE id = ?")
        .bind(&video_id)
        .execute(&db)
        .await
        .unwrap();

    let res = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/uploads/{video_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let row: (String,) = sqlx::query_as("SELECT status FROM videos WHERE id = ?")
        .bind(&video_id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(row.0, "processing");

    cleanup(&db, &s3, &video_id).await;
}

#[tokio::test]
async fn manifest_returns_400_when_video_not_ready() {
    let (app, db, s3) = build_test_app().await;

    let init_json = response_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/uploads/initiate")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "filename": "test.mp4",
                            "file_size": 5_000_000,
                            "mime_type": "video/mp4",
                            "part_count": 1
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap()
            .into_body(),
    )
    .await;

    let video_id = init_json["video_id"].as_str().unwrap().to_string();
    let share_id = init_json["share_id"].as_str().unwrap().to_string();

    sqlx::query("UPDATE videos SET status = 'processing' WHERE id = ?")
        .bind(&video_id)
        .execute(&db)
        .await
        .unwrap();

    let res = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/videos/{share_id}/manifest"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    cleanup(&db, &s3, &video_id).await;
}
