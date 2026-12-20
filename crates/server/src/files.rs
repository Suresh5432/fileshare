//! Kept files: encrypted file bodies an account keeps on the server, for example
//! the bodies of synced-folder files, so a device added later, or one that lost
//! its copy, can fetch them without another device resending.
//!
//! Any device of the account may create, upload, read and delete them; other
//! accounts cannot see them. They do not expire: the account's devices delete a
//! file once no folder lists it. Their total size is held to the plan's
//! `kept_files_quota_bytes`. The server never sees keys or plaintext.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::accounts::{AuthDevice, database_error, error, hex, storage_error, unhex, unhex_array};
use crate::blobs::Staged;
use crate::mailbox::MAX_CHUNK_BYTES;
use crate::{ApiError, AppState, mailbox_limits_for_owner};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

const MAX_CHUNKS: u32 = 1_000_000;
/// An upload left incomplete this long is dropped, releasing its quota.
const STALE_UPLOAD_HOURS: i64 = 24;

fn file_path_id(file_id: &str) -> ApiResult<[u8; 16]> {
    unhex_array(file_id).ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid file_id"))
}

pub(crate) fn user_bytes(auth: &AuthDevice) -> ApiResult<Vec<u8>> {
    unhex(&auth.user_id).ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid session"))
}

#[derive(Debug, Deserialize)]
pub struct CreateFileRequest {
    pub chunk_count: u32,
    /// Total ciphertext bytes to upload; counted against the quota.
    pub size_bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct FileRecord {
    pub file_id: String,
    pub chunk_count: u32,
    pub size_bytes: u64,
    pub complete: bool,
    /// Unix seconds.
    pub created_at: i64,
}

#[derive(Debug, Serialize)]
pub struct FileList {
    pub files: Vec<FileRecord>,
    pub used_bytes: u64,
    pub quota_bytes: u64,
}

fn record(row: &sqlx::postgres::PgRow) -> FileRecord {
    FileRecord {
        file_id: hex(&row.get::<Vec<u8>, _>("file_id")),
        chunk_count: row.get::<i32, _>("chunk_count") as u32,
        size_bytes: row.get::<i64, _>("size_bytes") as u64,
        complete: row.get::<bool, _>("complete"),
        created_at: row.get::<i64, _>("created_at"),
    }
}

const RECORD_COLUMNS: &str =
    "file_id, chunk_count, size_bytes, completed_at IS NOT NULL AS complete,
     floor(extract(epoch FROM created_at))::BIGINT AS created_at";

/// `PUT /v1/files/{file_id}`: start a kept file. Repeating the same request is
/// accepted, so an interrupted upload can resume.
pub async fn create_file(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(file_id): Path<String>,
    Json(request): Json<CreateFileRequest>,
) -> ApiResult<(StatusCode, Json<FileRecord>)> {
    let file_id = file_path_id(&file_id)?;
    let user = user_bytes(&auth)?;
    if request.chunk_count == 0 || request.chunk_count > MAX_CHUNKS {
        return Err(error(StatusCode::BAD_REQUEST, "invalid chunk_count"));
    }
    if request.size_bytes > u64::from(request.chunk_count) * MAX_CHUNK_BYTES as u64 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "size_bytes exceeds the chunks",
        ));
    }
    let size_bytes = i64::try_from(request.size_bytes)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid size_bytes"))?;
    let limits = mailbox_limits_for_owner(&state.pool, &auth.user_id)
        .await
        .map_err(database_error)?;

    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    // Serialize quota checks per account.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(format!("kept:{}", auth.user_id))
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    sqlx::query(
        "DELETE FROM kept_files WHERE user_id = $1 AND completed_at IS NULL
         AND created_at < now() - ($2 * interval '1 hour')",
    )
    .bind(&user)
    .bind(STALE_UPLOAD_HOURS)
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    if let Some(existing) = sqlx::query(&format!(
        "SELECT {RECORD_COLUMNS} FROM kept_files WHERE user_id = $1 AND file_id = $2"
    ))
    .bind(&user)
    .bind(file_id.as_slice())
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?
    {
        let existing = record(&existing);
        if existing.chunk_count != request.chunk_count || existing.size_bytes != request.size_bytes
        {
            return Err(error(
                StatusCode::CONFLICT,
                "a different file with this id exists",
            ));
        }
        return Ok((StatusCode::OK, Json(existing)));
    }
    let used: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(size_bytes), 0)::BIGINT FROM kept_files WHERE user_id = $1",
    )
    .bind(&user)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    if used.saturating_add(size_bytes) > limits.kept_files_quota_bytes as i64 {
        return Err(error(
            StatusCode::PAYMENT_REQUIRED,
            "kept files quota exceeded",
        ));
    }
    let row = sqlx::query(&format!(
        "INSERT INTO kept_files (user_id, file_id, chunk_count, size_bytes)
         VALUES ($1, $2, $3, $4) RETURNING {RECORD_COLUMNS}"
    ))
    .bind(&user)
    .bind(file_id.as_slice())
    .bind(request.chunk_count as i32)
    .bind(size_bytes)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(record(&row))))
}

/// `PUT /v1/files/{file_id}/chunks/{index}`: upload one chunk of an unfinished file.
pub async fn upload_chunk(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path((file_id, index)): Path<(String, u32)>,
    bytes: Bytes,
) -> ApiResult<StatusCode> {
    let file_id = file_path_id(&file_id)?;
    let user = user_bytes(&auth)?;
    if bytes.len() > MAX_CHUNK_BYTES {
        return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "chunk is too large"));
    }
    let staged = state
        .blobs
        .stage("files", bytes)
        .await
        .map_err(storage_error)?;
    let result = record_chunk(&state, &user, &file_id, index, &staged).await;
    if result.is_err() {
        staged.abandon(&state.pool).await;
    }
    result
}

async fn record_chunk(
    state: &AppState,
    user: &[u8],
    file_id: &[u8],
    index: u32,
    staged: &Staged,
) -> ApiResult<StatusCode> {
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    let file = sqlx::query(
        "SELECT chunk_count, size_bytes, uploaded_bytes, completed_at IS NOT NULL AS complete
         FROM kept_files WHERE user_id = $1 AND file_id = $2 FOR UPDATE",
    )
    .bind(user)
    .bind(file_id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "file not found"))?;
    if file.get::<bool, _>("complete") {
        return Err(error(StatusCode::CONFLICT, "file is already complete"));
    }
    if i64::from(index) >= i64::from(file.get::<i32, _>("chunk_count")) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "chunk index is out of range",
        ));
    }
    let previous: i64 = sqlx::query_scalar(
        "SELECT ciphertext_bytes::BIGINT FROM kept_file_chunks
         WHERE user_id = $1 AND file_id = $2 AND chunk_index = $3",
    )
    .bind(user)
    .bind(file_id)
    .bind(index as i32)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?
    .unwrap_or(0);
    let uploaded = file.get::<i64, _>("uploaded_bytes") - previous + i64::from(staged.len);
    if uploaded > file.get::<i64, _>("size_bytes") {
        return Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "upload exceeds the file's declared size",
        ));
    }
    sqlx::query(
        "INSERT INTO kept_file_chunks
             (user_id, file_id, chunk_index, ciphertext, object_key, ciphertext_bytes)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (user_id, file_id, chunk_index) DO UPDATE
         SET ciphertext = EXCLUDED.ciphertext, object_key = EXCLUDED.object_key,
             ciphertext_bytes = EXCLUDED.ciphertext_bytes",
    )
    .bind(user)
    .bind(file_id)
    .bind(index as i32)
    .bind(staged.inline.as_deref())
    .bind(staged.object_key.as_deref())
    .bind(staged.len)
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    sqlx::query("UPDATE kept_files SET uploaded_bytes = $3 WHERE user_id = $1 AND file_id = $2")
        .bind(user)
        .bind(file_id)
        .bind(uploaded)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/files/{file_id}/complete`: every chunk is uploaded; the file can be read.
pub async fn complete_file(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(file_id): Path<String>,
) -> ApiResult<StatusCode> {
    let file_id = file_path_id(&file_id)?;
    let user = user_bytes(&auth)?;
    let row = sqlx::query(
        "SELECT f.chunk_count,
                (SELECT count(*) FROM kept_file_chunks c
                 WHERE c.user_id = f.user_id AND c.file_id = f.file_id)::BIGINT AS uploaded
         FROM kept_files f WHERE f.user_id = $1 AND f.file_id = $2",
    )
    .bind(&user)
    .bind(file_id.as_slice())
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "file not found"))?;
    if row.get::<i64, _>("uploaded") != i64::from(row.get::<i32, _>("chunk_count")) {
        return Err(error(StatusCode::CONFLICT, "chunks are missing"));
    }
    sqlx::query(
        "UPDATE kept_files SET completed_at = COALESCE(completed_at, now())
         WHERE user_id = $1 AND file_id = $2",
    )
    .bind(&user)
    .bind(file_id.as_slice())
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/files/{file_id}/chunks/{index}`: read a chunk of a complete file.
pub async fn download_chunk(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path((file_id, index)): Path<(String, u32)>,
) -> ApiResult<Bytes> {
    let file_id = file_path_id(&file_id)?;
    let user = user_bytes(&auth)?;
    let stored: Option<(Option<Vec<u8>>, Option<String>)> = sqlx::query_as(
        "SELECT c.ciphertext, c.object_key FROM kept_file_chunks c
         JOIN kept_files f ON f.user_id = c.user_id AND f.file_id = c.file_id
         WHERE c.user_id = $1 AND c.file_id = $2 AND c.chunk_index = $3
           AND f.completed_at IS NOT NULL",
    )
    .bind(&user)
    .bind(file_id.as_slice())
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

/// `DELETE /v1/files/{file_id}`: drop a kept file and release its quota.
pub async fn delete_file(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(file_id): Path<String>,
) -> ApiResult<StatusCode> {
    let file_id = file_path_id(&file_id)?;
    let user = user_bytes(&auth)?;
    let deleted = sqlx::query("DELETE FROM kept_files WHERE user_id = $1 AND file_id = $2")
        .bind(&user)
        .bind(file_id.as_slice())
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    if deleted.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "file not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/files`: the account's kept files, oldest first, with the quota.
pub async fn list_files(
    auth: AuthDevice,
    State(state): State<AppState>,
) -> ApiResult<Json<FileList>> {
    let user = user_bytes(&auth)?;
    let limits = mailbox_limits_for_owner(&state.pool, &auth.user_id)
        .await
        .map_err(database_error)?;
    let rows = sqlx::query(&format!(
        "SELECT {RECORD_COLUMNS} FROM kept_files WHERE user_id = $1 ORDER BY created_at, file_id"
    ))
    .bind(&user)
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?;
    let files: Vec<FileRecord> = rows.iter().map(record).collect();
    Ok(Json(FileList {
        used_bytes: files.iter().map(|file| file.size_bytes).sum(),
        quota_bytes: limits.kept_files_quota_bytes,
        files,
    }))
}
