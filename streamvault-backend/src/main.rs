use axum::http::{header, HeaderValue, Method};
use sqlx::mysql::MySqlPoolOptions;
use streamvault_backend::{build_router, config::AppConfig, services::s3::S3Service, AppState};
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::trace::TraceLayer;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .json()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let config = AppConfig::from_env();

    let db = MySqlPoolOptions::new()
        .max_connections(config.db_pool_size)
        .connect(&config.database_url)
        .await
        .unwrap();

    sqlx::migrate!("./migrations").run(&db).await.unwrap();

    let s3 = S3Service::new(&config);

    let port = config.server_port;
    let state = AppState { db, s3, config };

    let cors_origins: Vec<HeaderValue> = state
        .config
        .cors_origin
        .split(',')
        .map(|o| {
            o.trim()
                .parse()
                .expect("CORS_ORIGIN contains an invalid origin")
        })
        .collect();

    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(cors_origins))
        .allow_methods([Method::GET, Method::POST, Method::DELETE])
        .allow_headers([header::CONTENT_TYPE]);

    let app = build_router(state)
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}"))
        .await
        .unwrap();
    tracing::info!("listening on http://0.0.0.0:{port}");
    axum::serve(listener, app).await.unwrap();
}
