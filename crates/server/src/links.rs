//! Share links: a file anyone with the link can download in a browser.
//!
//! The sender asks for a link id, encrypts the file with a fresh key using the link
//! id as the share id, uploads the chunks, and builds
//! `https://<server>/l/<link_id>#k=<key>&n=<name>`. Browsers never send the
//! `#fragment`, so the server holds only ciphertext and sizes: no key, no file name.
//! The page at `/l/<link_id>` decrypts in the browser with the same chunk code the
//! apps use, compiled to WebAssembly (`crates/link-wasm`, ADR 0006).

use axum::{
    Json,
    body::{Body, Bytes},
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::Response,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::accounts::{AuthDevice, database_error, error, hex, storage_error, unhex};
use crate::blobs::Staged;
use crate::mailbox::MAX_CHUNK_BYTES;
use crate::{ApiError, AppState, decode_share_id, mailbox_limits_for_owner};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

const MAX_CHUNKS: u32 = 1_000_000;

fn link_path_id(link_id: &str) -> ApiResult<Vec<u8>> {
    decode_share_id(link_id).ok_or_else(|| error(StatusCode::NOT_FOUND, "link not found"))
}

#[derive(Debug, Deserialize)]
pub struct CreateLinkRequest {
    /// Total ciphertext bytes; counted against the plan's link size.
    pub size_bytes: u64,
    pub chunk_size: u32,
    pub chunk_count: u32,
    /// 1 = ChaCha20-Poly1305, 2 = AES-256-GCM.
    pub cipher: u16,
    pub expires_days: Option<u32>,
    pub max_downloads: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct LinkRecord {
    pub link_id: String,
    /// Append `#k=<key>&n=<name>` to make the link.
    pub path: String,
    pub size_bytes: i64,
    pub chunk_count: i32,
    pub expires_at: String,
    pub completed: bool,
    pub download_count: i32,
    pub max_downloads: Option<i32>,
}

fn link_record(row: &sqlx::postgres::PgRow) -> LinkRecord {
    let link_id = hex(&row.get::<Vec<u8>, _>("link_id"));
    LinkRecord {
        path: format!("/l/{link_id}"),
        link_id,
        size_bytes: row.get("size_bytes"),
        chunk_count: row.get("chunk_count"),
        expires_at: row.get("expires_at"),
        completed: row.get("completed"),
        download_count: row.get("download_count"),
        max_downloads: row.get("max_downloads"),
    }
}

const RECORD_COLUMNS: &str = "link_id, size_bytes, chunk_count, expires_at::text AS expires_at, \
     completed_at IS NOT NULL AS completed, download_count, max_downloads";

/// `POST /v1/links`: reserve a link id within the plan's link limits.
pub async fn create_link(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<CreateLinkRequest>,
) -> ApiResult<(StatusCode, Json<LinkRecord>)> {
    if crypto::Cipher::from_id(request.cipher).is_none()
        || request.chunk_size == 0
        || request.chunk_size as usize > MAX_CHUNK_BYTES - 64
        || request.chunk_count > MAX_CHUNKS
        || request.max_downloads == Some(0)
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid link request"));
    }
    if request.size_bytes > u64::from(request.chunk_count) * (u64::from(request.chunk_size) + 16) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "size_bytes exceeds the chunks",
        ));
    }
    let limits = mailbox_limits_for_owner(&state.pool, &auth.user_id)
        .await
        .map_err(database_error)?;
    if request.size_bytes > limits.link_share_bytes {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "file is too large for a link on this plan",
        ));
    }
    let expires_days = request
        .expires_days
        .unwrap_or(limits.share_expiry_days)
        .clamp(1, limits.share_expiry_days);
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(format!("links:{}", auth.user_id))
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    if let Some(max) = limits.active_share_links {
        let active: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM link_shares WHERE owner_id = $1 AND expires_at > now()",
        )
        .bind(&auth.user_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(database_error)?;
        if active >= i64::from(max) {
            return Err(error(
                StatusCode::PAYMENT_REQUIRED,
                "active link limit reached for this plan",
            ));
        }
    }
    let link_id = &crypto::random_key()[..16];
    let row = sqlx::query(&format!(
        "INSERT INTO link_shares
         (link_id, owner_id, owner_device, cipher, chunk_size, chunk_count, size_bytes,
          max_downloads, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, now() + ($9 * interval '1 day'))
         RETURNING {RECORD_COLUMNS}"
    ))
    .bind(link_id)
    .bind(&auth.user_id)
    .bind(unhex(&auth.device_id).unwrap_or_default())
    .bind(request.cipher as i16)
    .bind(request.chunk_size as i32)
    .bind(request.chunk_count as i32)
    .bind(request.size_bytes as i64)
    .bind(request.max_downloads.map(|n| n.min(i32::MAX as u32) as i32))
    .bind(i64::from(expires_days))
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(link_record(&row))))
}

/// `GET /v1/links`: this account's unexpired links.
pub async fn list_links(
    auth: AuthDevice,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<LinkRecord>>> {
    let rows = sqlx::query(&format!(
        "SELECT {RECORD_COLUMNS} FROM link_shares
         WHERE owner_id = $1 AND expires_at > now() ORDER BY created_at"
    ))
    .bind(&auth.user_id)
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?;
    Ok(Json(rows.iter().map(link_record).collect()))
}

/// `DELETE /v1/links/{link_id}`: revoke a link. The ciphertext goes with it.
pub async fn delete_link(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(link_id): Path<String>,
) -> ApiResult<StatusCode> {
    let link_id = link_path_id(&link_id)?;
    let deleted = sqlx::query("DELETE FROM link_shares WHERE link_id = $1 AND owner_id = $2")
        .bind(&link_id)
        .bind(&auth.user_id)
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    if deleted.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "link not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /v1/links/{link_id}/chunks/{index}`: owner only, before completion, within
/// the declared size.
pub async fn upload_chunk(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path((link_id, index)): Path<(String, u32)>,
    bytes: Bytes,
) -> ApiResult<StatusCode> {
    let link_id = link_path_id(&link_id)?;
    if bytes.len() > MAX_CHUNK_BYTES {
        return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "chunk is too large"));
    }
    let staged = state
        .blobs
        .stage("links", bytes)
        .await
        .map_err(storage_error)?;
    let result = record_chunk(&state, &auth, &link_id, index, &staged).await;
    if result.is_err() {
        staged.abandon(&state.pool).await;
    }
    result
}

async fn record_chunk(
    state: &AppState,
    auth: &AuthDevice,
    link_id: &[u8],
    index: u32,
    staged: &Staged,
) -> ApiResult<StatusCode> {
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    let link = sqlx::query(
        "SELECT chunk_count, size_bytes, uploaded_bytes, completed_at IS NOT NULL AS completed
         FROM link_shares
         WHERE link_id = $1 AND owner_id = $2 AND expires_at > now() FOR UPDATE",
    )
    .bind(link_id)
    .bind(&auth.user_id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "link not found"))?;
    if link.get::<bool, _>("completed") {
        return Err(error(StatusCode::CONFLICT, "link is already complete"));
    }
    if i64::from(index) >= i64::from(link.get::<i32, _>("chunk_count")) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "chunk index is out of range",
        ));
    }
    let previous: i64 = sqlx::query_scalar(
        "SELECT ciphertext_bytes::BIGINT FROM link_chunks WHERE link_id = $1 AND chunk_index = $2",
    )
    .bind(link_id)
    .bind(index as i32)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?
    .unwrap_or(0);
    let uploaded = link.get::<i64, _>("uploaded_bytes") - previous + i64::from(staged.len);
    if uploaded > link.get::<i64, _>("size_bytes") {
        return Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "upload exceeds the link's declared size",
        ));
    }
    sqlx::query(
        "INSERT INTO link_chunks (link_id, chunk_index, ciphertext, object_key, ciphertext_bytes)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (link_id, chunk_index) DO UPDATE
         SET ciphertext = EXCLUDED.ciphertext, object_key = EXCLUDED.object_key,
             ciphertext_bytes = EXCLUDED.ciphertext_bytes",
    )
    .bind(link_id)
    .bind(index as i32)
    .bind(staged.inline.as_deref())
    .bind(staged.object_key.as_deref())
    .bind(staged.len)
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    sqlx::query("UPDATE link_shares SET uploaded_bytes = $2 WHERE link_id = $1")
        .bind(link_id)
        .bind(uploaded)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/links/{link_id}/complete`: every chunk is uploaded; the link goes live.
pub async fn complete_link(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(link_id): Path<String>,
) -> ApiResult<Json<LinkRecord>> {
    let link_id = link_path_id(&link_id)?;
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    let link = sqlx::query(
        "SELECT l.chunk_count,
                (SELECT COUNT(*) FROM link_chunks c WHERE c.link_id = l.link_id) AS uploaded
         FROM link_shares l
         WHERE l.link_id = $1 AND l.owner_id = $2 AND l.expires_at > now() FOR UPDATE",
    )
    .bind(&link_id)
    .bind(&auth.user_id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "link not found"))?;
    if link.get::<i64, _>("uploaded") != i64::from(link.get::<i32, _>("chunk_count")) {
        return Err(error(
            StatusCode::CONFLICT,
            "not every chunk has been uploaded",
        ));
    }
    let row = sqlx::query(&format!(
        "UPDATE link_shares SET completed_at = COALESCE(completed_at, now())
         WHERE link_id = $1 RETURNING {RECORD_COLUMNS}"
    ))
    .bind(&link_id)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    Ok(Json(link_record(&row)))
}

#[derive(Debug, Serialize)]
pub struct PublicLinkRecord {
    pub cipher: i16,
    pub chunk_size: i32,
    pub chunk_count: i32,
    pub size_bytes: i64,
    pub expires_at: String,
}

/// `GET /v1/public/links/{link_id}`: what the page needs to download. 404 unless the
/// link is complete, unexpired and has downloads left; the reason is not given.
pub async fn public_link(
    State(state): State<AppState>,
    Path(link_id): Path<String>,
) -> ApiResult<Json<PublicLinkRecord>> {
    let link_id = link_path_id(&link_id)?;
    let row = sqlx::query(
        "SELECT cipher, chunk_size, chunk_count, size_bytes, expires_at::text AS expires_at
         FROM link_shares
         WHERE link_id = $1 AND completed_at IS NOT NULL AND expires_at > now()
           AND (max_downloads IS NULL OR download_count < max_downloads)",
    )
    .bind(&link_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "link not found"))?;
    Ok(Json(PublicLinkRecord {
        cipher: row.get("cipher"),
        chunk_size: row.get("chunk_size"),
        chunk_count: row.get("chunk_count"),
        size_bytes: row.get("size_bytes"),
        expires_at: row.get("expires_at"),
    }))
}

/// `GET /v1/public/links/{link_id}/chunks/{index}`. Fetching chunk 0 starts a
/// download and counts against `max_downloads`; once the limit is reached no new
/// download can start.
pub async fn public_chunk(
    State(state): State<AppState>,
    Path((link_id, index)): Path<(String, u32)>,
) -> Result<Response, (StatusCode, Json<ApiError>)> {
    let link_id = link_path_id(&link_id)?;
    let live = if index == 0 {
        sqlx::query(
            "UPDATE link_shares SET download_count = download_count + 1
             WHERE link_id = $1 AND completed_at IS NOT NULL AND expires_at > now()
               AND (max_downloads IS NULL OR download_count < max_downloads)
             RETURNING 1",
        )
        .bind(&link_id)
        .fetch_optional(&state.pool)
        .await
        .map_err(database_error)?
        .is_some()
    } else {
        sqlx::query_scalar::<_, i32>(
            "SELECT 1 FROM link_shares
             WHERE link_id = $1 AND completed_at IS NOT NULL AND expires_at > now()
               AND download_count > 0",
        )
        .bind(&link_id)
        .fetch_optional(&state.pool)
        .await
        .map_err(database_error)?
        .is_some()
    };
    if !live {
        return Err(error(StatusCode::NOT_FOUND, "link not found"));
    }
    let (inline, object_key): (Option<Vec<u8>>, Option<String>) = sqlx::query_as(
        "SELECT ciphertext, object_key FROM link_chunks WHERE link_id = $1 AND chunk_index = $2",
    )
    .bind(&link_id)
    .bind(index as i32)
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "chunk not found"))?;
    let ciphertext = state
        .blobs
        .load(inline, object_key)
        .await
        .map_err(storage_error)?;
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(ciphertext))
        .expect("static headers are valid"))
}

// --- The page ---------------------------------------------------------------------

/// The content type of a file the built pages load, by its name. `None` for anything
/// that is not a plain name with one of these endings, so nothing else in the folder,
/// or outside it, is served.
fn asset_type(file: &str) -> Option<&'static str> {
    let plain = file
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if !plain || file.starts_with('.') {
        return None;
    }
    match file.rsplit_once('.')?.1 {
        "js" => Some("text/javascript; charset=utf-8"),
        "css" => Some("text/css; charset=utf-8"),
        "wasm" => Some("application/wasm"),
        _ => None,
    }
}

const PAGE_CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; \
     style-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; \
     form-action 'none'; frame-ancestors 'none'";

pub(crate) fn hardened(builder: axum::http::response::Builder) -> axum::http::response::Builder {
    builder
        .header(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(PAGE_CSP),
        )
        .header(header::REFERRER_POLICY, "no-referrer")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header("cross-origin-opener-policy", "same-origin")
        .header(header::CACHE_CONTROL, "no-store")
}

pub(crate) async fn read_asset(state: &AppState, file: &str) -> ApiResult<Vec<u8>> {
    let dir = state.web_link_dir.as_ref().ok_or_else(|| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "link page is not installed",
        )
    })?;
    tokio::fs::read(dir.join(file)).await.map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "link page is not installed",
        )
    })
}

/// `GET /l/{link_id}`: the download page. The same page for every link; it reads
/// the id from its path and the key from its fragment.
pub async fn page(
    State(state): State<AppState>,
    Path(link_id): Path<String>,
) -> Result<Response, (StatusCode, Json<ApiError>)> {
    link_path_id(&link_id)?;
    html_page(&state, "index.html").await
}

/// `GET /l/dashboard`: the web account page.
pub async fn dashboard(
    State(state): State<AppState>,
) -> Result<Response, (StatusCode, Json<ApiError>)> {
    html_page(&state, "dashboard.html").await
}

async fn html_page(state: &AppState, file: &str) -> ApiResult<Response> {
    let html = read_asset(state, file).await?;
    Ok(hardened(Response::builder())
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .body(Body::from(html))
        .expect("static headers are valid"))
}

/// `GET /l/assets/{file}`.
pub async fn asset(
    State(state): State<AppState>,
    Path(file): Path<String>,
) -> Result<Response, (StatusCode, Json<ApiError>)> {
    let missing = || error(StatusCode::NOT_FOUND, "not found");
    let content_type = asset_type(&file).ok_or_else(missing)?;
    let dir = state.web_link_dir.as_ref().ok_or_else(missing)?;
    let bytes = tokio::fs::read(dir.join(&file))
        .await
        .map_err(|_| missing())?;
    let mut response = hardened(Response::builder())
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from(bytes))
        .expect("static headers are valid");
    // The build names scripts and styles after their content, so a browser may keep them.
    // The WebAssembly has the same name in every version.
    if !file.ends_with(".wasm") {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::asset_type;

    #[test]
    fn only_scripts_styles_and_webassembly_with_plain_names_are_assets() {
        for good in [
            "home-CaIxI_wo.js",
            "mount-D7kp8SAc.css",
            "sharely_link.wasm",
        ] {
            assert!(asset_type(good).is_some(), "{good}");
        }
        for bad in [
            "",
            "js",
            ".js",
            "index.html",
            "app.js.map",
            "../secret.js",
            "a/b.js",
            "a\\b.js",
            "..",
        ] {
            assert!(asset_type(bad).is_none(), "{bad}");
        }
    }
}
