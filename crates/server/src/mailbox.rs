//! The mailbox: ciphertext held for recipients who are offline.
//!
//! A sender creates a mailbox share from its signed share header. The server checks
//! that the header is signed by the calling device, and learns from it which devices
//! may download (the header's recipients). It never sees content keys or plaintext.
//!
//! Chunks move either with the bearer token or through short-lived signed URLs
//! (`chunk-urls`), which need no token and so suit background transfers and,
//! later, an object store's own presigned URLs. Once every recipient has reported
//! the download, the share is deleted and its quota released; otherwise it expires.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
};
use crypto::keys::{SignContext, verify};
use hmac::{Hmac, KeyInit, Mac};
use proto::ShareHeader;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use sqlx::Row;

use crate::accounts::{AuthDevice, database_error, error, hex, storage_error, unhex, unhex_array};
use crate::blobs::Staged;
use crate::{ApiError, AppState, decode_share_id, mailbox_limits_for_owner};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

pub const MAX_CHUNK_BYTES: usize = 16 * 1024 * 1024;
const MAX_CHUNKS: u32 = 1_000_000;
const MAX_HEADER_BYTES: usize = 1024 * 1024;
pub const URL_LIFETIME_SECONDS: i64 = 15 * 60;
const MAX_URLS_PER_REQUEST: usize = 1024;

/// The bytes a share header's signature covers. Must match
/// `sharely_core::envelope`; a test checks the two against each other.
pub fn header_signing_bytes(header: &ShareHeader) -> Option<Vec<u8>> {
    let mut unsigned = header.clone();
    unsigned.signature.clear();
    proto::encode(&unsigned).ok()
}

fn share_path_id(share_id: &str) -> ApiResult<Vec<u8>> {
    decode_share_id(share_id).ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid share_id"))
}

fn device_bytes(auth: &AuthDevice) -> Vec<u8> {
    unhex(&auth.device_id).unwrap_or_default()
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

#[derive(Debug, Deserialize)]
pub struct CreateShareRequest {
    /// postcard-encoded, signed `proto::ShareHeader`, hex encoded.
    pub header: String,
    /// Total ciphertext bytes the sender will upload; counted against the quota.
    pub size_bytes: u64,
    pub expires_days: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct ShareRecord {
    pub share_id: String,
    pub owner_id: String,
    pub sender_device: String,
    pub size_bytes: i64,
    pub chunk_count: i32,
    pub expires_at: String,
    pub completed: bool,
    /// The signed header, hex encoded. Recipients need it to decrypt.
    pub header: String,
    pub recipients: Vec<RecipientRecord>,
}

#[derive(Debug, Serialize)]
pub struct RecipientRecord {
    pub device_id: String,
    pub downloaded: bool,
}

/// `PUT /v1/mailbox/shares/{share_id}`.
pub async fn create_share(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(share_id): Path<String>,
    Json(request): Json<CreateShareRequest>,
) -> ApiResult<(StatusCode, Json<ShareRecord>)> {
    let share_id_bytes = share_path_id(&share_id)?;
    let header_bytes = unhex(&request.header)
        .filter(|bytes| bytes.len() <= MAX_HEADER_BYTES)
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid header"))?;
    let header: ShareHeader = proto::decode(&header_bytes)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid header"))?;
    let me = device_bytes(&auth);
    if header.id.as_slice() != share_id_bytes.as_slice() {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "header is for another share",
        ));
    }
    if header.sender.as_slice() != me.as_slice() {
        return Err(error(
            StatusCode::FORBIDDEN,
            "header must be signed by the calling device",
        ));
    }
    if header.recipients.is_empty()
        || header.chunk_count > MAX_CHUNKS
        || header.chunk_size == 0
        || header.chunk_size as usize > MAX_CHUNK_BYTES - 64
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid header"));
    }
    let signing_public: Vec<u8> =
        sqlx::query_scalar("SELECT signing_public FROM devices WHERE device_id = $1")
            .bind(&me)
            .fetch_one(&state.pool)
            .await
            .map_err(database_error)?;
    let signing_public: [u8; 32] = signing_public
        .try_into()
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "stored key is corrupt"))?;
    let signature: [u8; 64] = header
        .signature
        .as_slice()
        .try_into()
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid header signature"))?;
    let signed = header_signing_bytes(&header)
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid header"))?;
    verify(
        &signing_public,
        SignContext::ShareHeader,
        &signed,
        &signature,
    )
    .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid header signature"))?;

    let limits = mailbox_limits_for_owner(&state.pool, &auth.user_id)
        .await
        .map_err(database_error)?;
    if request.size_bytes > limits.mailbox_share_bytes {
        return Err(error(StatusCode::BAD_REQUEST, "mailbox share is too large"));
    }
    if header.recipients.len() > limits.recipients_per_share as usize {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "too many recipients for the plan",
        ));
    }
    let max_ciphertext = u64::from(header.chunk_count) * (u64::from(header.chunk_size) + 16);
    if request.size_bytes > max_ciphertext {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "size_bytes exceeds the header's chunks",
        ));
    }
    let size_bytes = i64::try_from(request.size_bytes)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid size_bytes"))?;
    let expires_days = request
        .expires_days
        .unwrap_or(limits.share_expiry_days)
        .clamp(1, limits.share_expiry_days);

    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    // Serialize quota checks per owner.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(&auth.user_id)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    let quota_used: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(size_bytes), 0)::BIGINT FROM mailbox_shares
         WHERE owner_id = $1 AND expires_at > now()",
    )
    .bind(&auth.user_id)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    if quota_used.saturating_add(size_bytes) > limits.mailbox_quota_bytes as i64 {
        return Err(error(
            StatusCode::PAYMENT_REQUIRED,
            "mailbox quota exceeded",
        ));
    }
    let inserted = sqlx::query(
        r#"INSERT INTO mailbox_shares
           (share_id, owner_id, owner_device, header, chunk_count, size_bytes, expires_at)
           VALUES ($1, $2, $3, $4, $5, $6, now() + ($7 * interval '1 day'))
           ON CONFLICT (share_id) DO NOTHING"#,
    )
    .bind(&share_id_bytes)
    .bind(&auth.user_id)
    .bind(&me)
    .bind(&header_bytes)
    .bind(header.chunk_count as i32)
    .bind(size_bytes)
    .bind(i64::from(expires_days))
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    if inserted.rows_affected() == 0 {
        return Err(error(StatusCode::CONFLICT, "share already exists"));
    }
    // Not to whom the owner blocked, or who blocked them. In a group the others get it.
    let mut received = 0;
    for recipient in &header.recipients {
        received += sqlx::query(
            "INSERT INTO mailbox_recipients (share_id, device_id)
             SELECT $1, $2 WHERE NOT EXISTS (SELECT 1 FROM devices d
                 WHERE d.device_id = $2 AND is_blocked(d.user_id, decode($3, 'hex')))
             ON CONFLICT DO NOTHING",
        )
        .bind(&share_id_bytes)
        .bind(recipient.device_id.as_slice())
        .bind(&auth.user_id)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?
        .rows_affected();
    }
    if received == 0 {
        return Err(error(
            StatusCode::FORBIDDEN,
            "you cannot send files to this person",
        ));
    }
    transaction.commit().await.map_err(database_error)?;
    let record = load_share(&state, &share_id_bytes)
        .await?
        .ok_or_else(|| error(StatusCode::INTERNAL_SERVER_ERROR, "share vanished"))?;
    Ok((StatusCode::CREATED, Json(record)))
}

async fn load_share(state: &AppState, share_id: &[u8]) -> ApiResult<Option<ShareRecord>> {
    let Some(row) = sqlx::query(
        r#"SELECT owner_id, owner_device, header, size_bytes, chunk_count,
                  expires_at::text AS expires_at, completed_at IS NOT NULL AS completed
           FROM mailbox_shares WHERE share_id = $1 AND expires_at > now()"#,
    )
    .bind(share_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?
    else {
        return Ok(None);
    };
    let recipients = sqlx::query(
        "SELECT device_id, downloaded_at IS NOT NULL AS downloaded
         FROM mailbox_recipients WHERE share_id = $1 ORDER BY device_id",
    )
    .bind(share_id)
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?
    .iter()
    .map(|row| RecipientRecord {
        device_id: hex(&row.get::<Vec<u8>, _>("device_id")),
        downloaded: row.get("downloaded"),
    })
    .collect();
    Ok(Some(ShareRecord {
        share_id: hex(share_id),
        owner_id: row.get("owner_id"),
        sender_device: hex(&row.get::<Vec<u8>, _>("owner_device")),
        size_bytes: row.get("size_bytes"),
        chunk_count: row.get("chunk_count"),
        expires_at: row.get("expires_at"),
        completed: row.get("completed"),
        header: hex(&row.get::<Vec<u8>, _>("header")),
        recipients,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    Owner,
    Recipient,
}

/// Who the caller is to this share. Recipients only see completed shares; anyone
/// else gets 404, so share ids cannot be probed.
async fn access(state: &AppState, auth: &AuthDevice, share_id: &[u8]) -> ApiResult<Access> {
    let row = sqlx::query(
        r#"SELECT s.owner_id = $2 AS is_owner,
                  s.completed_at IS NOT NULL AS completed,
                  EXISTS(SELECT 1 FROM mailbox_recipients r
                         WHERE r.share_id = s.share_id AND r.device_id = $3) AS is_recipient
           FROM mailbox_shares s
           WHERE s.share_id = $1 AND s.expires_at > now()"#,
    )
    .bind(share_id)
    .bind(&auth.user_id)
    .bind(device_bytes(auth))
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?;
    match row {
        Some(row) if row.get::<bool, _>("is_owner") => Ok(Access::Owner),
        Some(row) if row.get::<bool, _>("is_recipient") && row.get::<bool, _>("completed") => {
            Ok(Access::Recipient)
        }
        _ => Err(error(StatusCode::NOT_FOUND, "share not found")),
    }
}

/// `GET /v1/mailbox/shares/{share_id}`: for the owner and, once complete, recipients.
pub async fn get_share(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(share_id): Path<String>,
) -> ApiResult<Json<ShareRecord>> {
    let share_id = share_path_id(&share_id)?;
    access(&state, &auth, &share_id).await?;
    load_share(&state, &share_id)
        .await?
        .map(Json)
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "share not found"))
}

/// `DELETE /v1/mailbox/shares/{share_id}`: the owner withdraws a share.
pub async fn delete_share(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(share_id): Path<String>,
) -> ApiResult<StatusCode> {
    let share_id = share_path_id(&share_id)?;
    let result = sqlx::query("DELETE FROM mailbox_shares WHERE share_id = $1 AND owner_id = $2")
        .bind(&share_id)
        .bind(&auth.user_id)
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    if result.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "share not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Store one chunk. Only before the share is completed, and never past the size
/// the owner declared (and paid quota for).
async fn put_chunk(state: &AppState, share_id: &[u8], index: u32, bytes: Bytes) -> ApiResult<()> {
    if bytes.len() > MAX_CHUNK_BYTES {
        return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "chunk is too large"));
    }
    let staged = state
        .blobs
        .stage("mailbox", bytes)
        .await
        .map_err(storage_error)?;
    let result = record_chunk(state, share_id, index, &staged).await;
    if result.is_err() {
        staged.abandon(&state.pool).await;
    }
    result
}

async fn record_chunk(
    state: &AppState,
    share_id: &[u8],
    index: u32,
    staged: &Staged,
) -> ApiResult<()> {
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    let share = sqlx::query(
        r#"SELECT chunk_count, size_bytes, uploaded_bytes, completed_at IS NOT NULL AS completed
           FROM mailbox_shares WHERE share_id = $1 AND expires_at > now() FOR UPDATE"#,
    )
    .bind(share_id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "share not found"))?;
    if share.get::<bool, _>("completed") {
        return Err(error(StatusCode::CONFLICT, "share is already complete"));
    }
    if i64::from(index) >= i64::from(share.get::<i32, _>("chunk_count")) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "chunk index is out of range",
        ));
    }
    let previous: i64 = sqlx::query_scalar(
        "SELECT ciphertext_bytes::BIGINT FROM mailbox_chunks
         WHERE share_id = $1 AND chunk_index = $2",
    )
    .bind(share_id)
    .bind(index as i32)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?
    .unwrap_or(0);
    let uploaded = share.get::<i64, _>("uploaded_bytes") - previous + i64::from(staged.len);
    if uploaded > share.get::<i64, _>("size_bytes") {
        return Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "upload exceeds the share's declared size",
        ));
    }
    sqlx::query(
        r#"INSERT INTO mailbox_chunks (share_id, chunk_index, ciphertext, object_key, ciphertext_bytes)
           VALUES ($1, $2, $3, $4, $5)
           ON CONFLICT (share_id, chunk_index) DO UPDATE
           SET ciphertext = EXCLUDED.ciphertext, object_key = EXCLUDED.object_key,
               ciphertext_bytes = EXCLUDED.ciphertext_bytes"#,
    )
    .bind(share_id)
    .bind(index as i32)
    .bind(staged.inline.as_deref())
    .bind(staged.object_key.as_deref())
    .bind(staged.len)
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    sqlx::query("UPDATE mailbox_shares SET uploaded_bytes = $2 WHERE share_id = $1")
        .bind(share_id)
        .bind(uploaded)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    Ok(())
}

async fn get_chunk(state: &AppState, share_id: &[u8], index: u32) -> ApiResult<Bytes> {
    let stored: Option<(Option<Vec<u8>>, Option<String>)> = sqlx::query_as(
        r#"SELECT c.ciphertext, c.object_key
           FROM mailbox_chunks c
           JOIN mailbox_shares s ON s.share_id = c.share_id
           WHERE c.share_id = $1 AND c.chunk_index = $2 AND s.expires_at > now()"#,
    )
    .bind(share_id)
    .bind(index as i32)
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?;
    let (inline, object_key) =
        stored.ok_or_else(|| error(StatusCode::NOT_FOUND, "chunk not found"))?;
    state
        .blobs
        .load(inline, object_key)
        .await
        .map_err(storage_error)
}

/// `PUT /v1/mailbox/shares/{share_id}/chunks/{index}`: owner only.
pub async fn upload_chunk(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path((share_id, index)): Path<(String, u32)>,
    bytes: Bytes,
) -> ApiResult<StatusCode> {
    let share_id = share_path_id(&share_id)?;
    if access(&state, &auth, &share_id).await? != Access::Owner {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only the owner uploads chunks",
        ));
    }
    put_chunk(&state, &share_id, index, bytes).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/mailbox/shares/{share_id}/chunks/{index}`: owner or recipient.
pub async fn download_chunk(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path((share_id, index)): Path<(String, u32)>,
) -> ApiResult<Bytes> {
    let share_id = share_path_id(&share_id)?;
    access(&state, &auth, &share_id).await?;
    get_chunk(&state, &share_id, index).await
}

/// `POST /v1/mailbox/shares/{share_id}/complete`: the owner finished uploading.
/// Every chunk must be present. Recipients are then notified.
pub async fn complete_share(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(share_id): Path<String>,
) -> ApiResult<Json<ShareRecord>> {
    let share_id = share_path_id(&share_id)?;
    if access(&state, &auth, &share_id).await? != Access::Owner {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only the owner completes a share",
        ));
    }
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    let row = sqlx::query(
        r#"SELECT s.chunk_count, s.completed_at IS NOT NULL AS completed,
                  (SELECT COUNT(*) FROM mailbox_chunks c WHERE c.share_id = s.share_id) AS uploaded
           FROM mailbox_shares s WHERE s.share_id = $1 FOR UPDATE"#,
    )
    .bind(&share_id)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    if !row.get::<bool, _>("completed") {
        if row.get::<i64, _>("uploaded") != i64::from(row.get::<i32, _>("chunk_count")) {
            return Err(error(
                StatusCode::CONFLICT,
                "not every chunk has been uploaded",
            ));
        }
        sqlx::query("UPDATE mailbox_shares SET completed_at = now() WHERE share_id = $1")
            .bind(&share_id)
            .execute(&mut *transaction)
            .await
            .map_err(database_error)?;
        // Wake each recipient. The payload carries no file name or sender, only
        // the share id the device then fetches with its own token.
        sqlx::query(
            r#"INSERT INTO push_notifications (device_id, kind, payload)
               SELECT device_id, 'mailbox_share', jsonb_build_object('share_id', $2::text)
               FROM mailbox_recipients WHERE share_id = $1"#,
        )
        .bind(&share_id)
        .bind(hex(&share_id))
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    }
    transaction.commit().await.map_err(database_error)?;
    load_share(&state, &share_id)
        .await?
        .map(Json)
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "share not found"))
}

#[derive(Debug, Serialize)]
pub struct DownloadedRecord {
    /// Recipients that have not downloaded yet. At zero the share is gone.
    pub remaining: i64,
}

/// `POST /v1/mailbox/shares/{share_id}/downloaded`: a recipient has the whole share.
pub async fn mark_downloaded(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(share_id): Path<String>,
) -> ApiResult<Json<DownloadedRecord>> {
    let share_id = share_path_id(&share_id)?;
    // A device of the sending account can be a recipient too (a send to the
    // account's other devices), so ask about this device, not the account.
    access(&state, &auth, &share_id).await?;
    let is_recipient: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(SELECT 1 FROM mailbox_recipients r
                         JOIN mailbox_shares s ON s.share_id = r.share_id
                         WHERE r.share_id = $1 AND r.device_id = $2
                           AND s.completed_at IS NOT NULL)"#,
    )
    .bind(&share_id)
    .bind(device_bytes(&auth))
    .fetch_one(&state.pool)
    .await
    .map_err(database_error)?;
    if !is_recipient {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only a recipient reports a download",
        ));
    }
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    sqlx::query("SELECT 1 FROM mailbox_shares WHERE share_id = $1 FOR UPDATE")
        .bind(&share_id)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    sqlx::query(
        "UPDATE mailbox_recipients SET downloaded_at = COALESCE(downloaded_at, now())
         WHERE share_id = $1 AND device_id = $2",
    )
    .bind(&share_id)
    .bind(device_bytes(&auth))
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    let remaining: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mailbox_recipients WHERE share_id = $1 AND downloaded_at IS NULL",
    )
    .bind(&share_id)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    if remaining == 0 {
        sqlx::query("DELETE FROM mailbox_shares WHERE share_id = $1")
            .bind(&share_id)
            .execute(&mut *transaction)
            .await
            .map_err(database_error)?;
    }
    transaction.commit().await.map_err(database_error)?;
    Ok(Json(DownloadedRecord { remaining }))
}

#[derive(Debug, Serialize)]
pub struct InboxEntry {
    pub share_id: String,
    pub sender_device: String,
    pub size_bytes: i64,
    pub chunk_count: i32,
    pub expires_at: String,
}

/// `GET /v1/mailbox/inbox`: completed shares waiting for this device. Devices without
/// push poll this; devices with push call it when woken.
pub async fn inbox(
    auth: AuthDevice,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<InboxEntry>>> {
    let rows = sqlx::query(
        r#"SELECT s.share_id, s.owner_device, s.size_bytes, s.chunk_count,
                  s.expires_at::text AS expires_at
           FROM mailbox_recipients r
           JOIN mailbox_shares s ON s.share_id = r.share_id
           WHERE r.device_id = $1 AND r.downloaded_at IS NULL
             AND s.completed_at IS NOT NULL AND s.expires_at > now()
           ORDER BY s.completed_at
           LIMIT 500"#,
    )
    .bind(device_bytes(&auth))
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?;
    Ok(Json(
        rows.iter()
            .map(|row| InboxEntry {
                share_id: hex(&row.get::<Vec<u8>, _>("share_id")),
                sender_device: hex(&row.get::<Vec<u8>, _>("owner_device")),
                size_bytes: row.get("size_bytes"),
                chunk_count: row.get("chunk_count"),
                expires_at: row.get("expires_at"),
            })
            .collect(),
    ))
}

// --- Signed chunk URLs ------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UrlMethod {
    Get,
    Put,
}

impl UrlMethod {
    fn as_str(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Put => "put",
        }
    }
}

fn url_signature(
    key: &[u8; 32],
    method: UrlMethod,
    share_id: &[u8],
    index: u32,
    expires: i64,
) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(b"sharely-mailbox-url/v1\0");
    mac.update(method.as_str().as_bytes());
    mac.update(b"\0");
    mac.update(share_id);
    mac.update(&index.to_be_bytes());
    mac.update(&expires.to_be_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn check_url_signature(
    key: &[u8; 32],
    method: UrlMethod,
    share_id: &[u8],
    index: u32,
    expires: i64,
    signature: &str,
) -> bool {
    let Some(signature) = unhex(signature) else {
        return false;
    };
    if expires < unix_now() || expires > unix_now() + URL_LIFETIME_SECONDS {
        return false;
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(b"sharely-mailbox-url/v1\0");
    mac.update(method.as_str().as_bytes());
    mac.update(b"\0");
    mac.update(share_id);
    mac.update(&index.to_be_bytes());
    mac.update(&expires.to_be_bytes());
    mac.verify_slice(&signature).is_ok()
}

#[derive(Debug, Deserialize)]
pub struct ChunkUrlRequest {
    pub method: UrlMethod,
    pub chunks: Vec<u32>,
}

#[derive(Debug, Serialize)]
pub struct ChunkUrl {
    pub index: u32,
    /// Path and query, relative to the server's base URL.
    pub url: String,
}

#[derive(Debug, Serialize)]
pub struct ChunkUrlsRecord {
    pub expires_at: i64,
    pub urls: Vec<ChunkUrl>,
}

/// `POST /v1/mailbox/shares/{share_id}/chunk-urls`: URLs that move chunks without a
/// token for the next 15 minutes. Upload URLs for the owner, download URLs for the
/// owner or a recipient.
pub async fn chunk_urls(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(share_id): Path<String>,
    Json(request): Json<ChunkUrlRequest>,
) -> ApiResult<Json<ChunkUrlsRecord>> {
    let share_bytes = share_path_id(&share_id)?;
    let access = access(&state, &auth, &share_bytes).await?;
    if request.method == UrlMethod::Put && access != Access::Owner {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only the owner uploads chunks",
        ));
    }
    if request.chunks.len() > MAX_URLS_PER_REQUEST {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "too many chunks in one request",
        ));
    }
    let chunk_count: i32 =
        sqlx::query_scalar("SELECT chunk_count FROM mailbox_shares WHERE share_id = $1")
            .bind(&share_bytes)
            .fetch_one(&state.pool)
            .await
            .map_err(database_error)?;
    if request
        .chunks
        .iter()
        .any(|&index| i64::from(index) >= i64::from(chunk_count))
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "chunk index is out of range",
        ));
    }
    let expires = unix_now() + URL_LIFETIME_SECONDS;
    let urls = request
        .chunks
        .iter()
        .map(|&index| ChunkUrl {
            index,
            url: format!(
                "/v1/mailbox/blobs/{share_id}/{index}?op={}&expires={expires}&sig={}",
                request.method.as_str(),
                hex(&url_signature(
                    &state.url_key,
                    request.method,
                    &share_bytes,
                    index,
                    expires
                ))
            ),
        })
        .collect();
    Ok(Json(ChunkUrlsRecord {
        expires_at: expires,
        urls,
    }))
}

#[derive(Debug, Deserialize)]
pub struct SignedUrlQuery {
    pub op: UrlMethod,
    pub expires: i64,
    pub sig: String,
}

fn check_query(
    state: &AppState,
    share_id: &[u8],
    index: u32,
    query: &SignedUrlQuery,
    method: UrlMethod,
) -> ApiResult<()> {
    if query.op != method
        || !check_url_signature(
            &state.url_key,
            method,
            share_id,
            index,
            query.expires,
            &query.sig,
        )
    {
        return Err(error(StatusCode::FORBIDDEN, "invalid or expired URL"));
    }
    Ok(())
}

/// `PUT /v1/mailbox/blobs/{share_id}/{index}?op=put&...`.
pub async fn put_blob(
    State(state): State<AppState>,
    Path((share_id, index)): Path<(String, u32)>,
    Query(query): Query<SignedUrlQuery>,
    bytes: Bytes,
) -> ApiResult<StatusCode> {
    let share_id = share_path_id(&share_id)?;
    check_query(&state, &share_id, index, &query, UrlMethod::Put)?;
    put_chunk(&state, &share_id, index, bytes).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/mailbox/blobs/{share_id}/{index}?op=get&...`.
pub async fn get_blob(
    State(state): State<AppState>,
    Path((share_id, index)): Path<(String, u32)>,
    Query(query): Query<SignedUrlQuery>,
) -> ApiResult<Bytes> {
    let share_id = share_path_id(&share_id)?;
    check_query(&state, &share_id, index, &query, UrlMethod::Get)?;
    get_chunk(&state, &share_id, index).await
}

// --- Push registration -------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct PushRegistration {
    /// "apns" or "fcm".
    pub platform: String,
    pub token: String,
}

/// `PUT /v1/push/registration`: this device's push token.
pub async fn register_push(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<PushRegistration>,
) -> ApiResult<StatusCode> {
    if !matches!(request.platform.as_str(), "apns" | "fcm")
        || request.token.is_empty()
        || request.token.len() > 4096
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid push registration"));
    }
    sqlx::query(
        r#"INSERT INTO push_registrations (device_id, platform, token)
           VALUES ($1, $2, $3)
           ON CONFLICT (device_id) DO UPDATE
           SET platform = EXCLUDED.platform, token = EXCLUDED.token, updated_at = now()"#,
    )
    .bind(device_bytes(&auth))
    .bind(&request.platform)
    .bind(&request.token)
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /v1/push/registration`.
pub async fn unregister_push(
    auth: AuthDevice,
    State(state): State<AppState>,
) -> ApiResult<StatusCode> {
    sqlx::query("DELETE FROM push_registrations WHERE device_id = $1")
        .bind(device_bytes(&auth))
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A fresh random key for signing chunk URLs, or the one in
/// `SHARELY_URL_SIGNING_KEY` (64 hex characters), which every server instance behind
/// one address must share.
pub fn url_key_from_env() -> [u8; 32] {
    std::env::var("SHARELY_URL_SIGNING_KEY")
        .ok()
        .and_then(|value| unhex_array::<32>(&value))
        .unwrap_or_else(crypto::random_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_signatures_bind_method_share_chunk_and_expiry() {
        let key = [3u8; 32];
        let expires = unix_now() + 60;
        let sig = hex(&url_signature(&key, UrlMethod::Get, &[1; 16], 4, expires));
        assert!(check_url_signature(
            &key,
            UrlMethod::Get,
            &[1; 16],
            4,
            expires,
            &sig
        ));
        assert!(!check_url_signature(
            &key,
            UrlMethod::Put,
            &[1; 16],
            4,
            expires,
            &sig
        ));
        assert!(!check_url_signature(
            &key,
            UrlMethod::Get,
            &[2; 16],
            4,
            expires,
            &sig
        ));
        assert!(!check_url_signature(
            &key,
            UrlMethod::Get,
            &[1; 16],
            5,
            expires,
            &sig
        ));
        assert!(!check_url_signature(
            &key,
            UrlMethod::Get,
            &[1; 16],
            4,
            expires + 1,
            &sig
        ));
        assert!(!check_url_signature(
            &[4; 32],
            UrlMethod::Get,
            &[1; 16],
            4,
            expires,
            &sig
        ));
        // Expired, or further out than any URL this server issues.
        let past = unix_now() - 1;
        let old = hex(&url_signature(&key, UrlMethod::Get, &[1; 16], 4, past));
        assert!(!check_url_signature(
            &key,
            UrlMethod::Get,
            &[1; 16],
            4,
            past,
            &old
        ));
        let far = unix_now() + URL_LIFETIME_SECONDS + 600;
        let long = hex(&url_signature(&key, UrlMethod::Get, &[1; 16], 4, far));
        assert!(!check_url_signature(
            &key,
            UrlMethod::Get,
            &[1; 16],
            4,
            far,
            &long
        ));
    }
}
