//! Synced documents: the server orders and stores encrypted ops it cannot read.
//!
//! A device posts a signed `proto::SyncOpItem` for a document; the server checks that
//! the calling device signed it, that the header names this document, and that it is
//! addressed only to active devices of the caller's account, then appends it to the
//! account's log with a sequence. A snapshot (`?snapshot_through=N`) also deletes the
//! document's ops up to `N`, which compacts the log. Devices learn which documents
//! changed from `GET /v1/sync/changes` (long poll) and fetch ops after the last one
//! they applied.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
};
use crypto::keys::{SignContext, verify};
use proto::{ShareKind, SyncOpItem};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::accounts::{AuthDevice, database_error, error, hex, unhex};
use crate::mailbox::header_signing_bytes;
use crate::{ApiError, AppState};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

/// The core's largest op (1.5 MB of automerge bytes) plus header and wrapped keys.
pub const MAX_OP_BYTES: usize = 1536 * 1024 + 64 * 1024;
const MAX_WAIT_SECONDS: u64 = 25;
const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 200;
/// Stop filling a page of ops past this many bytes.
const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;

fn doc_path_id(doc_id: &str) -> ApiResult<[u8; 16]> {
    unhex(doc_id)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid doc_id"))
}

#[derive(Debug, Deserialize)]
pub struct PostQuery {
    /// Set for a snapshot: delete this document's ops with sequence up to this.
    pub snapshot_through: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct PostedOp {
    pub seq: i64,
}

/// `POST /v1/sync/docs/{doc_id}/ops`, body: an encoded `proto::SyncOpItem`.
pub async fn post_op(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(doc_id): Path<String>,
    Query(query): Query<PostQuery>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<PostedOp>)> {
    let doc_id = doc_path_id(&doc_id)?;
    if body.len() > MAX_OP_BYTES {
        return Err(error(StatusCode::PAYLOAD_TOO_LARGE, "op is too large"));
    }
    let item: SyncOpItem =
        proto::decode(&body).map_err(|_| error(StatusCode::BAD_REQUEST, "invalid op"))?;
    let header = &item.header;
    let me = unhex(&auth.device_id).unwrap_or_default();
    let user_id = unhex(&auth.user_id).unwrap_or_default();
    if header.kind != (ShareKind::SyncOp { doc: doc_id })
        || header.chunk_count != 1
        || header.recipients.is_empty()
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid op for this document",
        ));
    }
    if header.sender.as_slice() != me.as_slice() {
        return Err(error(
            StatusCode::FORBIDDEN,
            "op must be signed by the calling device",
        ));
    }
    let signing_public: Vec<u8> =
        sqlx::query_scalar("SELECT signing_public FROM devices WHERE device_id = $1")
            .bind(&me)
            .fetch_one(&state.pool)
            .await
            .map_err(database_error)?;
    let verified = (|| {
        let public: [u8; 32] = signing_public.as_slice().try_into().ok()?;
        let signature: [u8; 64] = header.signature.as_slice().try_into().ok()?;
        let signed = header_signing_bytes(header)?;
        verify(&public, SignContext::ShareHeader, &signed, &signature).ok()
    })();
    if verified.is_none() {
        return Err(error(StatusCode::BAD_REQUEST, "invalid op signature"));
    }
    let own: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT device_id FROM devices WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(&user_id)
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?;
    let mut recipients: Vec<Vec<u8>> = Vec::with_capacity(header.recipients.len());
    for recipient in &header.recipients {
        let device = recipient.device_id.to_vec();
        if !own.contains(&device) || recipients.contains(&device) {
            return Err(error(
                StatusCode::FORBIDDEN,
                "ops go only to the account's active devices",
            ));
        }
        recipients.push(device);
    }

    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    if let Some(through) = query.snapshot_through {
        sqlx::query("DELETE FROM sync_ops WHERE user_id = $1 AND doc_id = $2 AND seq <= $3")
            .bind(&user_id)
            .bind(doc_id.as_slice())
            .bind(through)
            .execute(&mut *transaction)
            .await
            .map_err(database_error)?;
    }
    let seq: i64 = sqlx::query_scalar(
        "INSERT INTO sync_ops (user_id, doc_id, sender_device, op, is_snapshot)
         VALUES ($1, $2, $3, $4, $5) RETURNING seq",
    )
    .bind(&user_id)
    .bind(doc_id.as_slice())
    .bind(&me)
    .bind(body.as_ref())
    .bind(query.snapshot_through.is_some())
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    let others: Vec<Vec<u8>> = recipients.into_iter().filter(|d| *d != me).collect();
    sqlx::query(
        r#"INSERT INTO push_notifications (device_id, kind, payload)
           SELECT unnest($1::BYTEA[]), 'sync_doc', jsonb_build_object('doc_id', $2::TEXT)"#,
    )
    .bind(&others)
    .bind(hex(&doc_id))
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    state.documents.notify_waiters();
    Ok((StatusCode::CREATED, Json(PostedOp { seq })))
}

#[derive(Debug, Deserialize)]
pub struct OpsQuery {
    #[serde(default)]
    pub after: i64,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct OpRecord {
    pub seq: i64,
    /// The encoded `proto::SyncOpItem`, hex.
    pub op: String,
}

#[derive(Debug, Serialize)]
pub struct OpsPage {
    pub ops: Vec<OpRecord>,
    /// More ops follow; ask again with `after` set to the last `seq`.
    pub more: bool,
}

/// `GET /v1/sync/docs/{doc_id}/ops?after=&limit=`: the document's ops in order.
pub async fn list_ops(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(doc_id): Path<String>,
    Query(query): Query<OpsQuery>,
) -> ApiResult<Json<OpsPage>> {
    let doc_id = doc_path_id(&doc_id)?;
    let user_id = unhex(&auth.user_id).unwrap_or_default();
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let rows: Vec<(i64, Vec<u8>)> = sqlx::query_as(
        "SELECT seq, op FROM sync_ops WHERE user_id = $1 AND doc_id = $2 AND seq > $3
         ORDER BY seq LIMIT $4",
    )
    .bind(&user_id)
    .bind(doc_id.as_slice())
    .bind(query.after)
    .bind(limit + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?;
    let mut more = rows.len() as i64 > limit;
    let mut ops = Vec::new();
    let mut bytes = 0;
    for (seq, op) in rows.into_iter().take(limit as usize) {
        if !ops.is_empty() && bytes + op.len() > MAX_PAGE_BYTES {
            more = true;
            break;
        }
        bytes += op.len();
        ops.push(OpRecord { seq, op: hex(&op) });
    }
    Ok(Json(OpsPage { ops, more }))
}

#[derive(Debug, Deserialize)]
pub struct ChangesQuery {
    #[serde(default)]
    pub after: i64,
    #[serde(default)]
    pub wait: u64,
}

#[derive(Debug, Serialize)]
pub struct ChangedDoc {
    pub doc_id: String,
    pub latest_seq: i64,
}

#[derive(Debug, Serialize)]
pub struct Changes {
    pub docs: Vec<ChangedDoc>,
    /// Pass as `after` next time.
    pub cursor: i64,
}

/// `GET /v1/sync/changes?after=&wait=`: documents with ops newer than `after`,
/// waiting up to `wait` seconds (at most 25) for one.
pub async fn changes(
    auth: AuthDevice,
    State(state): State<AppState>,
    Query(query): Query<ChangesQuery>,
) -> ApiResult<Json<Changes>> {
    let user_id = unhex(&auth.user_id).unwrap_or_default();
    let deadline =
        tokio::time::Instant::now() + Duration::from_secs(query.wait.min(MAX_WAIT_SECONDS));
    loop {
        let notified = state.documents.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let rows: Vec<(Vec<u8>, i64)> = sqlx::query_as(
            "SELECT doc_id, max(seq) FROM sync_ops WHERE user_id = $1 AND seq > $2
             GROUP BY doc_id ORDER BY max(seq)",
        )
        .bind(&user_id)
        .bind(query.after)
        .fetch_all(&state.pool)
        .await
        .map_err(database_error)?;
        if !rows.is_empty() {
            let cursor = rows
                .iter()
                .map(|(_, seq)| *seq)
                .max()
                .unwrap_or(query.after);
            let docs = rows
                .into_iter()
                .map(|(doc_id, latest_seq)| ChangedDoc {
                    doc_id: hex(&doc_id),
                    latest_seq,
                })
                .collect();
            return Ok(Json(Changes { docs, cursor }));
        }
        if tokio::time::timeout_at(deadline, notified).await.is_err() {
            return Ok(Json(Changes {
                docs: Vec::new(),
                cursor: query.after,
            }));
        }
    }
}

/// `DELETE /v1/sync/docs/{doc_id}`: drop a document's ops from the server. Devices
/// delete documents with an edit (`delete_document`); this frees the storage after.
pub async fn delete_doc(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(doc_id): Path<String>,
) -> ApiResult<StatusCode> {
    let doc_id = doc_path_id(&doc_id)?;
    let user_id = unhex(&auth.user_id).unwrap_or_default();
    sqlx::query("DELETE FROM sync_ops WHERE user_id = $1 AND doc_id = $2")
        .bind(&user_id)
        .bind(doc_id.as_slice())
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}
