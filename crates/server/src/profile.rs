//! An account's profile: its picture, its age, and what it sent and received (ADR 0016).
//!
//! Browsers report a transfer once it is complete, as only they know how long it took,
//! and files sent nearby never pass through here. The numbers are shown to the account
//! itself and nothing is decided by them.

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::accounts::{AuthDevice, database_error, error, unhex_array};
use crate::files::user_bytes;
use crate::{ApiError, AppState};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

/// Pictures the web pages have (`apps/web-link/src/lib/avatars.js`).
const AVATARS: i16 = 40;
/// Transfers that stay listed for an account. The totals count all of them.
const KEPT: i64 = 500;
const PAGE: i64 = 30;
const MAX_BYTES: i64 = 1 << 44;
const MAX_MS: i64 = 30 * 86_400_000;
/// Reports from one account: this many at once, regained over a day.
const REPORTS: f64 = 2000.0;
const REPORT_SECONDS: f64 = 86_400.0 / REPORTS;

#[derive(Debug, Default, Serialize)]
pub struct Totals {
    files: i64,
    size_bytes: i64,
    duration_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct Profile {
    username: Option<String>,
    contact: Option<String>,
    avatar: Option<i16>,
    /// Seconds since 1970.
    created_at: i64,
    sent: Totals,
    received: Totals,
}

/// `GET /v1/profile`.
pub async fn show(auth: AuthDevice, State(state): State<AppState>) -> ApiResult<Json<Profile>> {
    let user = user_bytes(&auth)?;
    let row = sqlx::query(
        "SELECT a.avatar, EXTRACT(EPOCH FROM a.created_at)::BIGINT AS created_at,
                l.username, l.contact
         FROM accounts a LEFT JOIN logins l ON l.user_id = a.user_id WHERE a.user_id = $1",
    )
    .bind(&user)
    .fetch_one(&state.pool)
    .await
    .map_err(database_error)?;
    let mut profile = Profile {
        username: row.get("username"),
        contact: row.get("contact"),
        avatar: row.get("avatar"),
        created_at: row.get("created_at"),
        sent: Totals::default(),
        received: Totals::default(),
    };
    let totals = sqlx::query(
        "SELECT direction, files, size_bytes, duration_ms FROM transfer_totals WHERE user_id = $1",
    )
    .bind(&user)
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?;
    for row in &totals {
        let total = Totals {
            files: row.get("files"),
            size_bytes: row.get("size_bytes"),
            duration_ms: row.get("duration_ms"),
        };
        if row.get::<&str, _>("direction") == "sent" {
            profile.sent = total;
        } else {
            profile.received = total;
        }
    }
    Ok(Json(profile))
}

#[derive(Debug, Deserialize)]
pub struct Change {
    /// A picture's number, or nothing for none.
    avatar: Option<i16>,
}

/// `PUT /v1/profile`: choose a picture. People nearby, friends and groups see it.
pub async fn change(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<Change>,
) -> ApiResult<StatusCode> {
    if request
        .avatar
        .is_some_and(|avatar| !(0..AVATARS).contains(&avatar))
    {
        return Err(error(StatusCode::BAD_REQUEST, "there is no such picture"));
    }
    sqlx::query("UPDATE accounts SET avatar = $2 WHERE user_id = $1")
        .bind(user_bytes(&auth)?)
        .bind(request.avatar)
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Sent,
    Received,
}

impl Direction {
    fn text(&self) -> &'static str {
        match self {
            Self::Sent => "sent",
            Self::Received => "received",
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Report {
    transfer_id: String,
    direction: Direction,
    size_bytes: i64,
    duration_ms: i64,
}

/// `POST /v1/profile/history`: a transfer this browser completed.
pub async fn report(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<Report>,
) -> ApiResult<StatusCode> {
    let id: Option<[u8; 16]> = unhex_array(&request.transfer_id);
    let (Some(id), 1..=MAX_BYTES, 0..=MAX_MS) = (id, request.size_bytes, request.duration_ms)
    else {
        return Err(error(StatusCode::BAD_REQUEST, "invalid transfer"));
    };
    let user = user_bytes(&auth)?;
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    let granted: f64 = sqlx::query_scalar("SELECT granted FROM rate_limit_take($1, 1, $2, $3)")
        .bind(format!("profile:{}", auth.user_id))
        .bind(REPORTS)
        .bind(REPORT_SECONDS)
        .fetch_one(&mut *transaction)
        .await
        .map_err(database_error)?;
    if granted < 1.0 {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many requests; try again later",
        ));
    }
    let added = sqlx::query(
        "INSERT INTO transfer_history (user_id, transfer_id, direction, size_bytes, duration_ms)
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (user_id, transfer_id) DO NOTHING",
    )
    .bind(&user)
    .bind(id.as_slice())
    .bind(request.direction.text())
    .bind(request.size_bytes)
    .bind(request.duration_ms)
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?
    .rows_affected();
    if added > 0 {
        sqlx::query(
            "INSERT INTO transfer_totals AS t (user_id, direction, files, size_bytes, duration_ms)
             VALUES ($1, $2, 1, $3, $4)
             ON CONFLICT (user_id, direction) DO UPDATE SET files = t.files + 1,
                 size_bytes = t.size_bytes + EXCLUDED.size_bytes,
                 duration_ms = t.duration_ms + EXCLUDED.duration_ms",
        )
        .bind(&user)
        .bind(request.direction.text())
        .bind(request.size_bytes)
        .bind(request.duration_ms)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        sqlx::query(
            "DELETE FROM transfer_history WHERE user_id = $1 AND id <=
                 (SELECT id FROM transfer_history WHERE user_id = $1
                  ORDER BY id DESC OFFSET $2 LIMIT 1)",
        )
        .bind(&user)
        .bind(KEPT)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    }
    transaction.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct Wanted {
    /// Only those older than the transfer with this id.
    before: Option<i64>,
    direction: Option<Direction>,
}

#[derive(Debug, Serialize)]
pub struct Transfer {
    id: i64,
    direction: String,
    size_bytes: i64,
    duration_ms: i64,
    /// Seconds since 1970.
    finished_at: i64,
}

#[derive(Debug, Serialize)]
pub struct History {
    transfers: Vec<Transfer>,
    more: bool,
}

/// `GET /v1/profile/history`: the newest transfers first.
pub async fn history(
    auth: AuthDevice,
    State(state): State<AppState>,
    Query(wanted): Query<Wanted>,
) -> ApiResult<Json<History>> {
    let mut transfers: Vec<Transfer> = sqlx::query(
        "SELECT id, direction, size_bytes, duration_ms,
                EXTRACT(EPOCH FROM finished_at)::BIGINT AS finished_at
         FROM transfer_history
         WHERE user_id = $1 AND ($2::BIGINT IS NULL OR id < $2)
           AND ($3::TEXT IS NULL OR direction = $3)
         ORDER BY id DESC LIMIT $4",
    )
    .bind(user_bytes(&auth)?)
    .bind(wanted.before)
    .bind(wanted.direction.as_ref().map(Direction::text))
    .bind(PAGE + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?
    .iter()
    .map(|row| Transfer {
        id: row.get("id"),
        direction: row.get("direction"),
        size_bytes: row.get("size_bytes"),
        duration_ms: row.get("duration_ms"),
        finished_at: row.get("finished_at"),
    })
    .collect();
    let more = transfers.len() > PAGE as usize;
    transfers.truncate(PAGE as usize);
    Ok(Json(History { transfers, more }))
}

/// `DELETE /v1/profile/history`: forget the transfers and their totals.
pub async fn clear(auth: AuthDevice, State(state): State<AppState>) -> ApiResult<StatusCode> {
    let user = user_bytes(&auth)?;
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    for query in [
        "DELETE FROM transfer_history WHERE user_id = $1",
        "DELETE FROM transfer_totals WHERE user_id = $1",
    ] {
        sqlx::query(query)
            .bind(&user)
            .execute(&mut *transaction)
            .await
            .map_err(database_error)?;
    }
    transaction.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}
