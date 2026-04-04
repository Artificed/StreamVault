mod config;
mod handlers;
mod models;
mod services;

use axum::{routing::{get, post}, Router};
use config::AppConfig;
use services::s3::S3Service;
use sqlx::mysql::MySqlPoolOptions;
use axum::http::{header, HeaderValue, Method};
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

#[derive(Clone)]
pub struct AppState {
    pub db: sqlx::MySqlPool,
    pub s3: S3Service,
    pub config: AppConfig,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    dotenvy::dotenv().ok();
    let config = AppConfig::from_env();

    let db = MySqlPoolOptions::new()
        .max_connections(config.db_pool_size)
        .connect(&config.database_url)
        .await
        .unwrap();

    sqlx::migrate!("./migrations")
        .run(&db)
        .await
        .unwrap();

    let s3 = S3Service::new(&config);

    let port = config.server_port;
    let state = AppState { db, s3, config };

    let cors_origin: HeaderValue = state
        .config
        .cors_origin
        .parse()
        .expect("CORS_ORIGIN must be a valid origin");

    let cors = CorsLayer::new()
        .allow_origin(cors_origin)
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([header::CONTENT_TYPE]);

    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/api/uploads/initiate", post(handlers::upload::initiate))
        .route("/api/uploads/{id}/complete", post(handlers::upload::complete))
        .route("/api/videos", get(handlers::video::list_videos))
        .route("/api/videos/{share_id}", get(handlers::video::get_video))
        .route("/api/videos/{share_id}/manifest", get(handlers::video::get_manifest))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}"))
        .await
        .unwrap();
    tracing::info!("listening on http://0.0.0.0:{port}");
    axum::serve(listener, app).await.unwrap();
}
