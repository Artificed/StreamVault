mod config;
mod models;

use axum::{routing::get, Router};
use config::AppConfig;

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();
    let _config = AppConfig::from_env();
    let app = Router::new().route("/health", get(|| async { "ok" }));

    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await.unwrap();
    println!("listening on http://localhost:8080");
    axum::serve(listener, app).await.unwrap();
}
