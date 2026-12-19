//! Development helper: create a share link for a local file against a database, so
//! the link page can be tried in a browser.
//!
//!     DATABASE_URL=postgres://... cargo run -p sharely-server --example demo_link -- \
//!         <file> http://127.0.0.1:8080
//!
//! It drives the server's own router in-process (no network) with a throwaway
//! account, then prints a link the running server will serve.

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use crypto::keys::{DeviceKeys, SignContext};
use serde_json::{Value, json};
use sharely_core::link::{LINK_CIPHER, link_layout, link_url, prepare_link_upload};
use sharely_server::accounts::{auth_message, hex, unhex};
use sharely_server::{AppState, migrate, router};
use tower::ServiceExt;

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Body,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn json_body(value: Value) -> Body {
    Body::from(value.to_string())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let file = std::path::PathBuf::from(args.next().expect("usage: demo_link <file> <base-url>"));
    let base_url = args
        .next()
        .unwrap_or_else(|| "http://127.0.0.1:8080".into());
    let pool = sqlx::PgPool::connect(&std::env::var("DATABASE_URL")?).await?;
    migrate(&pool).await?;
    let app = router(AppState::new(pool));

    let keys = DeviceKeys::generate();
    let chain = [crypto::chain::genesis(&keys, "demo", 1)?];
    let entries: Vec<String> = chain
        .iter()
        .map(|e| hex(&proto::encode(e).unwrap()))
        .collect();
    let (status, _) = call(
        &app,
        "POST",
        "/v1/accounts",
        None,
        json_body(json!({ "chain": entries })),
    )
    .await;
    anyhow::ensure!(status == StatusCode::CREATED, "account: {status}");
    let device = keys.public().device_id();
    let (_, challenge) = call(
        &app,
        "POST",
        "/v1/auth/challenge",
        None,
        json_body(json!({ "device_id": hex(&device) })),
    )
    .await;
    let nonce = unhex(challenge["nonce"].as_str().unwrap()).unwrap();
    let signature = keys.sign(SignContext::AuthChallenge, &auth_message(&nonce, &device));
    let (_, token) = call(
        &app,
        "POST",
        "/v1/auth/token",
        None,
        json_body(json!({
            "device_id": hex(&device), "nonce": hex(&nonce), "signature": hex(&signature)
        })),
    )
    .await;
    let token = token["token"].as_str().unwrap().to_owned();

    let chunk_size = 256 * 1024;
    let (chunk_count, size_bytes) = link_layout(std::fs::metadata(&file)?.len(), chunk_size)?;
    let (status, link) = call(
        &app,
        "POST",
        "/v1/links",
        Some(&token),
        json_body(json!({
            "size_bytes": size_bytes, "chunk_size": chunk_size, "chunk_count": chunk_count,
            "cipher": LINK_CIPHER.id()
        })),
    )
    .await;
    anyhow::ensure!(status == StatusCode::CREATED, "link: {status} {link}");
    let link_hex = link["link_id"].as_str().unwrap().to_owned();
    let link_id: [u8; 16] = unhex(&link_hex).unwrap().try_into().unwrap();
    let work = std::env::temp_dir().join(format!("sharely-demo-link-{link_hex}"));
    let upload = prepare_link_upload(&file, chunk_size, &link_id, &work)?;
    for (index, path) in upload.chunk_paths.iter().enumerate() {
        let (status, _) = call(
            &app,
            "PUT",
            &format!("/v1/links/{link_hex}/chunks/{index}"),
            Some(&token),
            Body::from(std::fs::read(path)?),
        )
        .await;
        anyhow::ensure!(status == StatusCode::NO_CONTENT, "chunk {index}: {status}");
    }
    let (status, _) = call(
        &app,
        "POST",
        &format!("/v1/links/{link_hex}/complete"),
        Some(&token),
        Body::empty(),
    )
    .await;
    anyhow::ensure!(status == StatusCode::OK, "complete: {status}");
    let _ = std::fs::remove_dir_all(work);
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    println!("{}", link_url(&base_url, &link_id, &upload.key, &name));
    Ok(())
}
