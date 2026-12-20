//! Helpers shared by the database integration tests.
#![allow(dead_code)]

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use crypto::chain::{genesis, verify_chain};
use crypto::keys::{DeviceKeys, SignContext};
use proto::ChainEntry;
use serde_json::{Value, json};
use sharely_server::accounts::{auth_message, hex, unhex};
use sharely_server::payments::PaymentConfig;
use sharely_server::{AppState, migrate, router};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

pub async fn pool() -> Option<PgPool> {
    let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL not set; skipping database integration test");
        return None;
    };
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&url)
        .await
        .expect("connect to TEST_DATABASE_URL");
    migrate(&pool).await.expect("migrations apply");
    Some(pool)
}

/// The bucket from `SHARELY_S3_*` when the environment names one (CI runs the
/// server tests against MinIO), otherwise Postgres.
pub fn blob_store() -> sharely_server::blobs::BlobStore {
    sharely_server::blobs::BlobStore::from_env().expect("SHARELY_S3_* configuration")
}

pub async fn app() -> Option<Router> {
    app_with(PaymentConfig::default()).await
}

pub async fn app_with(payments: PaymentConfig) -> Option<Router> {
    let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL not set; skipping database integration test");
        return None;
    };
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&url)
        .await
        .expect("connect to TEST_DATABASE_URL");
    migrate(&pool).await.expect("migrations apply");
    Some(router(
        AppState::new(pool)
            .with_payments(payments)
            .with_blob_store(blob_store()),
    ))
}

pub async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let request = match body {
        Some(body) => request
            .header("content-type", "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

pub fn chain_json(chain: &[ChainEntry]) -> Value {
    json!({ "chain": chain.iter().map(|e| hex(&proto::encode(e).unwrap())).collect::<Vec<_>>() })
}

pub async fn login(app: &Router, keys: &DeviceKeys) -> (StatusCode, Option<String>) {
    let device_id = keys.public().device_id();
    let (status, challenge) = call(
        app,
        Method::POST,
        "/v1/auth/challenge",
        None,
        Some(json!({ "device_id": hex(&device_id) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let nonce = unhex(challenge["nonce"].as_str().unwrap()).unwrap();
    let signature = keys.sign(
        SignContext::AuthChallenge,
        &auth_message(&nonce, &device_id),
    );
    let (status, token) = call(
        app,
        Method::POST,
        "/v1/auth/token",
        None,
        Some(json!({
            "device_id": hex(&device_id),
            "nonce": hex(&nonce),
            "signature": hex(&signature),
        })),
    )
    .await;
    (status, token["token"].as_str().map(str::to_owned))
}

/// Creates an account with one device and returns its chain.
pub async fn new_account(app: &Router, keys: &DeviceKeys) -> Vec<ChainEntry> {
    let chain = vec![genesis(keys, "phone", 1).unwrap()];
    let (status, body) = call(
        app,
        Method::POST,
        "/v1/accounts",
        None,
        Some(chain_json(&chain)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        body["user_id"].as_str().unwrap(),
        hex(&verify_chain(&chain).unwrap().user_id)
    );
    chain
}

pub async fn raw(app: &Router, uri: &str, signature: Option<&str>, body: &str) -> StatusCode {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(signature) = signature {
        request = request.header("sharely-signature", signature);
    }
    let request = request.body(Body::from(body.to_owned())).unwrap();
    app.clone().oneshot(request).await.unwrap().status()
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

pub async fn call_bytes(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 32 << 20).await.unwrap();
    (status, bytes.to_vec())
}
