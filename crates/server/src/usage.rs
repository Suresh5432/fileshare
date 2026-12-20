//! `GET /v1/usage`: what the account uses of its plan's server allowances, so the
//! apps can show it and explain a refusal. Counted the same way as the checks
//! that refuse a new share, link or kept file.

use axum::{Json, extract::State, http::StatusCode};
use serde::Serialize;

use crate::accounts::{AuthDevice, database_error};
use crate::{ApiError, AppState, mailbox_limits_for_owner};

#[derive(Debug, Serialize)]
pub struct UsageRecord {
    pub plan_id: String,
    /// Mailbox shares not yet expired, counted against `mailbox_quota_bytes`.
    pub mailbox_used_bytes: u64,
    pub mailbox_quota_bytes: u64,
    pub mailbox_shares: u64,
    pub mailbox_share_bytes: u64,
    pub recipients_per_share: u32,
    pub share_expiry_days: u32,
    /// Share links not yet expired.
    pub active_share_links: u64,
    /// `None` means unlimited.
    pub active_share_links_limit: Option<u32>,
    pub link_share_bytes: u64,
    /// Synced-folder files kept on the server.
    pub kept_files_used_bytes: u64,
    pub kept_files_quota_bytes: u64,
}

pub async fn usage(
    State(state): State<AppState>,
    auth: AuthDevice,
) -> Result<Json<UsageRecord>, (StatusCode, Json<ApiError>)> {
    let user = &auth.user_id;
    let limits = mailbox_limits_for_owner(&state.pool, user)
        .await
        .map_err(database_error)?;
    let plan_id: String = sqlx::query_scalar(
        "SELECT e.plan_id FROM billing_entitlements e
         JOIN billing_plans p ON p.id = e.plan_id
         WHERE e.user_id = $1 AND p.active = TRUE
           AND (e.valid_until IS NULL OR e.valid_until > now())",
    )
    .bind(user)
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?
    .unwrap_or_else(|| "free".into());
    let (mailbox_used, mailbox_shares): (i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(size_bytes), 0)::BIGINT, COUNT(*)
         FROM mailbox_shares WHERE owner_id = $1 AND expires_at > now()",
    )
    .bind(user)
    .fetch_one(&state.pool)
    .await
    .map_err(database_error)?;
    let links: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM link_shares WHERE owner_id = $1 AND expires_at > now()",
    )
    .bind(user)
    .fetch_one(&state.pool)
    .await
    .map_err(database_error)?;
    // Kept files are keyed by the raw user id, the rest by its hex.
    let kept: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(size_bytes), 0)::BIGINT FROM kept_files WHERE user_id = $1",
    )
    .bind(crate::files::user_bytes(&auth)?)
    .fetch_one(&state.pool)
    .await
    .map_err(database_error)?;
    let count = |value: i64| u64::try_from(value).unwrap_or(0);
    Ok(Json(UsageRecord {
        plan_id,
        mailbox_used_bytes: count(mailbox_used),
        mailbox_quota_bytes: limits.mailbox_quota_bytes,
        mailbox_shares: count(mailbox_shares),
        mailbox_share_bytes: limits.mailbox_share_bytes,
        recipients_per_share: limits.recipients_per_share,
        share_expiry_days: limits.share_expiry_days,
        active_share_links: count(links),
        active_share_links_limit: limits.active_share_links,
        link_share_bytes: limits.link_share_bytes,
        kept_files_used_bytes: count(kept),
        kept_files_quota_bytes: limits.kept_files_quota_bytes,
    }))
}
