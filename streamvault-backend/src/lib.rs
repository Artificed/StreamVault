pub mod config;
pub mod handlers;
pub mod models;
pub mod services;

use axum::{
    routing::{delete, get, post},
    Router,
};

#[derive(Clone)]
pub struct AppState {
    pub db: sqlx::MySqlPool,
    pub s3: services::s3::S3Service,
    pub config: config::AppConfig,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/api/uploads/initiate", post(handlers::upload::initiate))
        .route(
            "/api/uploads/{id}/complete",
            post(handlers::upload::complete),
        )
        .route("/api/uploads/{id}", delete(handlers::upload::abort))
        .route("/api/videos", get(handlers::video::list_videos))
        .route("/api/videos/{share_id}", get(handlers::video::get_video))
        .route(
            "/api/videos/{share_id}/manifest",
            get(handlers::video::get_manifest),
        )
        .with_state(state)
}
