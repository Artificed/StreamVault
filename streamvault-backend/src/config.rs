use std::env;

#[derive(Clone)]
pub struct AppConfig {
    pub database_url: String,
    pub server_port: u16,
    pub api_base_url: String,
    pub s3_endpoint: String,
    pub s3_public_url: String,
    pub s3_bucket: String,
    pub s3_region: String,
    pub s3_access_key_id: String,
    pub s3_secret_access_key: String,
    pub cors_origin: String,
    pub db_pool_size: u32,
}

impl AppConfig {
    pub fn from_env() -> Self {
        Self {
            database_url: required("DATABASE_URL"),
            server_port: env::var("SERVER_PORT")
                .unwrap_or_else(|_| "8080".to_string())
                .parse()
                .expect("SERVER_PORT must be a valid port number"),
            api_base_url: env::var("API_BASE_URL")
                .unwrap_or_else(|_| "http://localhost:8080".to_string()),
            s3_endpoint: required("S3_ENDPOINT"),
            s3_public_url: env::var("S3_PUBLIC_URL").unwrap_or_else(|_| required("S3_ENDPOINT")),
            s3_bucket: required("S3_BUCKET_NAME"),
            s3_region: env::var("AWS_REGION").unwrap_or_else(|_| "us-east-1".to_string()),
            s3_access_key_id: required("AWS_ACCESS_KEY_ID"),
            s3_secret_access_key: required("AWS_SECRET_ACCESS_KEY"),
            cors_origin: env::var("CORS_ORIGIN").unwrap_or_else(|_| "http://localhost".to_string()),
            db_pool_size: env::var("DB_POOL_SIZE")
                .unwrap_or_else(|_| "10".to_string())
                .parse()
                .expect("DB_POOL_SIZE must be a valid number"),
        }
    }
}

fn required(key: &str) -> String {
    env::var(key).unwrap_or_else(|_| panic!("Missing required env var: {key}"))
}
