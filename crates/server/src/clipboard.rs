//! Clipboard sync relay. Devices post an encrypted, signed `proto::ClipboardItem`;
//! the server checks that the calling device signed it and that every recipient is
//! an active device of the same account (clipboard items never go to contacts),
//! numbers it with a sequence, and keeps only the newest item per account for ten
//! minutes. Other devices long-poll for an item newer than the one they applied and
//! get a content-free push.
//!
//! Waiters are woken through one in-process `Notify`; with several server instances
//! a waiter on another instance sees the item at its next poll (the client's poll
//! interval bounds that), or via push.

use axum::{
    Json,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use crypto::keys::{SignContext, verify};
use proto::{ClipboardItem, ShareKind};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::accounts::{AuthDevice, database_error, error, unhex};
use crate::mailbox::header_signing_bytes;
use crate::{ApiError, AppState};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

/// Clipboard content limit (1 MB) plus room for the payload encoding and tag.
pub const MAX_ITEM_BYTES: usize = 1024 * 1024 + 64 * 1024;
pub const TTL_SECONDS: i64 = 10 * 60;
const MAX_WAIT_SECONDS: u64 = 25;
/// Response header carrying the item's sequence.
pub const SEQ_HEADER: &str = "sharely-clipboard-seq";

#[derive(Debug, Serialize)]
pub struct PostedItem {
    pub seq: i64,
}

/// `POST /v1/clipboard`, body: an encoded `proto::ClipboardItem`.
pub async fn post_item(
    auth: AuthDevice,
    State(state): State<AppState>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<PostedItem>)> {
    if body.len() > MAX_ITEM_BYTES {
        return Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "clipboard item is too large",
        ));
    }
    let item: ClipboardItem = proto::decode(&body)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid clipboard item"))?;
    let header = &item.header;
    let me = unhex(&auth.device_id).unwrap_or_default();
    let user_id = unhex(&auth.user_id).unwrap_or_default();
    if header.kind != ShareKind::Clipboard
        || header.chunk_count != 1
        || header.recipients.is_empty()
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid clipboard item"));
    }
    if header.sender.as_slice() != me.as_slice() {
        return Err(error(
            StatusCode::FORBIDDEN,
            "item must be signed by the calling device",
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
        return Err(error(StatusCode::BAD_REQUEST, "invalid item signature"));
    }

    let own: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT device_id FROM devices WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(&user_id)
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?;
    let mut recipients = Vec::with_capacity(header.recipients.len());
    for recipient in &header.recipients {
        let device = recipient.device_id.to_vec();
        if device == me || !own.contains(&device) || recipients.contains(&device) {
            return Err(error(
                StatusCode::FORBIDDEN,
                "clipboard items go only to the account's other active devices",
            ));
        }
        recipients.push(device);
    }

    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    let seq: i64 = sqlx::query_scalar(
        "INSERT INTO clipboard_items (user_id, sender_device, recipients, item, expires_at)
         VALUES ($1, $2, $3, $4, now() + make_interval(secs => $5))
         RETURNING seq",
    )
    .bind(&user_id)
    .bind(&me)
    .bind(&recipients)
    .bind(body.as_ref())
    .bind(TTL_SECONDS as f64)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    // Last writer wins: only the newest item is ever delivered.
    sqlx::query("DELETE FROM clipboard_items WHERE user_id = $1 AND seq < $2")
        .bind(&user_id)
        .bind(seq)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    sqlx::query(
        r#"INSERT INTO push_notifications (device_id, kind, payload)
           SELECT unnest($1::BYTEA[]), 'clipboard', jsonb_build_object('seq', $2::BIGINT)"#,
    )
    .bind(&recipients)
    .bind(seq)
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    state.clipboard.notify_waiters();
    Ok((StatusCode::CREATED, Json(PostedItem { seq })))
}

#[derive(Debug, Deserialize)]
pub struct PollQuery {
    /// The newest sequence the device has applied.
    #[serde(default)]
    pub after: i64,
    /// Seconds to wait for a newer item (long poll), at most 25.
    #[serde(default)]
    pub wait: u64,
}

/// `GET /v1/clipboard?after=<seq>&wait=<seconds>`: the newest item addressed to the
/// calling device if it is newer than `after`, else 204 once `wait` has passed.
pub async fn poll_item(
    auth: AuthDevice,
    State(state): State<AppState>,
    Query(query): Query<PollQuery>,
) -> ApiResult<Response> {
    let me = unhex(&auth.device_id).unwrap_or_default();
    let user_id = unhex(&auth.user_id).unwrap_or_default();
    let deadline =
        tokio::time::Instant::now() + Duration::from_secs(query.wait.min(MAX_WAIT_SECONDS));
    loop {
        // Register before looking, so an item posted in between still wakes us.
        let notified = state.clipboard.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let row: Option<(i64, Vec<u8>)> = sqlx::query_as(
            "SELECT seq, item FROM clipboard_items
             WHERE user_id = $1 AND seq > $2 AND expires_at > now() AND $3 = ANY(recipients)
             ORDER BY seq DESC LIMIT 1",
        )
        .bind(&user_id)
        .bind(query.after)
        .bind(&me)
        .fetch_optional(&state.pool)
        .await
        .map_err(database_error)?;
        if let Some((seq, item)) = row {
            let mut headers = HeaderMap::new();
            headers.insert(SEQ_HEADER, HeaderValue::from(seq));
            headers.insert(
                axum::http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            headers.insert(
                axum::http::header::CACHE_CONTROL,
                HeaderValue::from_static("no-store"),
            );
            return Ok((StatusCode::OK, headers, item).into_response());
        }
        if tokio::time::timeout_at(deadline, notified).await.is_err() {
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
    }
}

/// `DELETE /v1/clipboard`: drop the account's item, for example when the user
/// clears the clipboard or turns sync off.
pub async fn clear(auth: AuthDevice, State(state): State<AppState>) -> ApiResult<StatusCode> {
    let user_id = unhex(&auth.user_id).unwrap_or_default();
    sqlx::query("DELETE FROM clipboard_items WHERE user_id = $1")
        .bind(&user_id)
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}
