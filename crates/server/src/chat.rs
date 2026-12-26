//! Messages between friends and in groups (ADR 0017).
//!
//! A message is sealed in the browser like a file for a mailbox: a signed header with
//! the key for each device that may read it, and one encrypted body. The server sees who
//! wrote where and when, never what. Files themselves go through the mailbox; a message
//! only refers to them.

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use sqlx::{Row, postgres::PgRow};
use std::time::Duration;

use crate::accounts::{AuthDevice, database_error, error, hex, unhex, unhex_array};
use crate::files::user_bytes;
use crate::{ApiError, AppState};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

const POLL: Duration = Duration::from_secs(20);
/// How often a poll looks for messages that came through other server instances.
const LOOK: Duration = Duration::from_secs(3);
const PAGE: i64 = 40;
/// Room for the devices of a full group.
const MAX_HEADER: usize = 64 * 1024;
const MAX_BODY: usize = 24 * 1024;
/// Messages from one account: this many at once, then one a second.
const MESSAGES: f64 = 120.0;

/// The chats of account `$1`: its friends, and the groups it joined.
const PLACES: &str = "SELECT CASE WHEN asker = $1 THEN asked ELSE asker END AS friend,
        NULL::BYTEA AS group_id
     FROM connections WHERE state = 'accepted' AND (asker = $1 OR asked = $1)
     UNION ALL
     SELECT NULL::BYTEA, group_id FROM share_group_members WHERE user_id = $1 AND accepted";
/// Whether message `m` belongs to chat `p` of account `$1`.
const IN_PLACE: &str = "(m.group_id = p.group_id OR (m.group_id IS NULL
     AND LEAST(m.sender, m.recipient) = LEAST($1, p.friend)
     AND GREATEST(m.sender, m.recipient) = GREATEST($1, p.friend)))";
/// What is read of a message `m`.
const MESSAGE: &str = "m.id, m.message_id, m.sender, m.sender_device, m.header, m.body,
     EXTRACT(EPOCH FROM m.sent_at)::BIGINT AS sent_at";

/// A chat: one of the two is given.
#[derive(Debug, Deserialize)]
pub struct Place {
    friend: Option<String>,
    group: Option<String>,
}

type Found = (Option<Vec<u8>>, Option<Vec<u8>>);

impl Place {
    /// The ids of the friend or group, if the account may write there.
    async fn find(&self, state: &AppState, me: &[u8]) -> ApiResult<Found> {
        let bad = || error(StatusCode::BAD_REQUEST, "invalid chat");
        let found: Found = match (&self.friend, &self.group) {
            (Some(friend), None) => (
                Some(unhex_array::<32>(friend).ok_or_else(bad)?.to_vec()),
                None,
            ),
            (None, Some(group)) => (
                None,
                Some(unhex_array::<16>(group).ok_or_else(bad)?.to_vec()),
            ),
            _ => return Err(bad()),
        };
        let open: bool = sqlx::query_scalar(&format!(
            "SELECT EXISTS (SELECT 1 FROM ({PLACES}) p WHERE p.friend = $2 OR p.group_id = $3)"
        ))
        .bind(me)
        .bind(&found.0)
        .bind(&found.1)
        .fetch_one(&state.pool)
        .await
        .map_err(database_error)?;
        if !open {
            return Err(error(
                StatusCode::NOT_FOUND,
                "you are not friends, or no longer in that group",
            ));
        }
        Ok(found)
    }
}

#[derive(Debug, Serialize)]
pub struct Chat {
    friend: Option<String>,
    group: Option<String>,
    /// The id of the newest message, 0 for none.
    newest: i64,
    /// That message, sealed as ever, for the list of chats.
    last: Option<Message>,
    /// At most 100 are counted.
    unread: i64,
}

#[derive(Debug, Serialize)]
pub struct Chats {
    chats: Vec<Chat>,
    /// What helps two browsers find a direct way to each other.
    stun_urls: Vec<String>,
}

/// `GET /v1/chat`: every chat, with how much of it is unread.
pub async fn list(auth: AuthDevice, State(state): State<AppState>) -> ApiResult<Json<Chats>> {
    let chats = sqlx::query(&format!(
        "SELECT p.friend, p.group_id, x.*,
                (SELECT COUNT(*) FROM (SELECT 1 FROM chat_messages m
                     WHERE {IN_PLACE} AND m.sender <> $1 AND m.id > COALESCE(r.last_id, 0)
                     LIMIT 100) q) AS unread
         FROM ({PLACES}) p
         LEFT JOIN chat_reads r
             ON r.user_id = $1 AND (r.friend = p.friend OR r.group_id = p.group_id)
         LEFT JOIN LATERAL (SELECT {MESSAGE} FROM chat_messages m
             WHERE {IN_PLACE} AND m.id > COALESCE(r.from_id, 0)
             ORDER BY m.id DESC LIMIT 1) x ON TRUE"
    ))
    .bind(user_bytes(&auth)?)
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?
    .iter()
    .map(|row| {
        let newest: Option<i64> = row.get("id");
        Chat {
            friend: row.get::<Option<Vec<u8>>, _>("friend").map(|id| hex(&id)),
            group: row.get::<Option<Vec<u8>>, _>("group_id").map(|id| hex(&id)),
            newest: newest.unwrap_or(0),
            last: newest.map(|_| Message::read(row)),
            unread: row.get("unread"),
        }
    })
    .collect();
    Ok(Json(Chats {
        chats,
        stun_urls: state.stun_urls.to_vec(),
    }))
}

#[derive(Debug, Deserialize)]
pub struct Wanted {
    friend: Option<String>,
    group: Option<String>,
    /// Only those older than the message with this id.
    before: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Message {
    id: i64,
    message_id: String,
    sender: String,
    sender_device: String,
    header: String,
    body: String,
    /// Seconds since 1970.
    sent_at: i64,
}

impl Message {
    fn read(row: &PgRow) -> Self {
        let text = |name: &str| hex(&row.get::<Vec<u8>, _>(name));
        Message {
            id: row.get("id"),
            message_id: text("message_id"),
            sender: text("sender"),
            sender_device: text("sender_device"),
            header: text("header"),
            body: text("body"),
            sent_at: row.get("sent_at"),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Messages {
    /// Oldest first.
    messages: Vec<Message>,
    more: bool,
}

/// `GET /v1/chat/messages`: the newest messages of a chat, or those before one.
pub async fn messages(
    auth: AuthDevice,
    State(state): State<AppState>,
    Query(wanted): Query<Wanted>,
) -> ApiResult<Json<Messages>> {
    let me = user_bytes(&auth)?;
    let place = Place {
        friend: wanted.friend,
        group: wanted.group,
    };
    let (friend, group) = place.find(&state, &me).await?;
    let mut messages: Vec<Message> = sqlx::query(&format!(
        "SELECT {MESSAGE}
         FROM (SELECT $2::BYTEA AS friend, $3::BYTEA AS group_id) p
         LEFT JOIN chat_reads r
             ON r.user_id = $1 AND (r.friend = p.friend OR r.group_id = p.group_id)
         JOIN chat_messages m ON {IN_PLACE}
         WHERE m.id > COALESCE(r.from_id, 0) AND ($4::BIGINT IS NULL OR m.id < $4)
         ORDER BY m.id DESC LIMIT $5"
    ))
    .bind(&me)
    .bind(&friend)
    .bind(&group)
    .bind(wanted.before)
    .bind(PAGE + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?
    .iter()
    .map(Message::read)
    .collect();
    let more = messages.len() > PAGE as usize;
    messages.truncate(PAGE as usize);
    messages.reverse();
    Ok(Json(Messages { messages, more }))
}

#[derive(Debug, Deserialize)]
pub struct Outgoing {
    #[serde(flatten)]
    place: Place,
    message_id: String,
    header: String,
    body: String,
}

#[derive(Debug, Serialize)]
pub struct Sent {
    id: i64,
}

/// `POST /v1/chat/messages`.
pub async fn send(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<Outgoing>,
) -> ApiResult<(StatusCode, Json<Sent>)> {
    let me = user_bytes(&auth)?;
    let sized = |text: &str, most: usize| {
        unhex(text).filter(|bytes| !bytes.is_empty() && bytes.len() <= most)
    };
    let (Some(message_id), Some(header), Some(body), Some(device)) = (
        unhex_array::<16>(&request.message_id),
        sized(&request.header, MAX_HEADER),
        sized(&request.body, MAX_BODY),
        unhex(&auth.device_id),
    ) else {
        return Err(error(StatusCode::BAD_REQUEST, "invalid message"));
    };
    let (friend, group) = request.place.find(&state, &me).await?;
    let granted: f64 = sqlx::query_scalar("SELECT granted FROM rate_limit_take($1, 1, $2, 1)")
        .bind(format!("chat:{}", auth.user_id))
        .bind(MESSAGES)
        .fetch_one(&state.pool)
        .await
        .map_err(database_error)?;
    if granted < 1.0 {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many messages; wait a moment",
        ));
    }
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    // Ids are given out before a transaction ends. One at a time, so that nobody hears of
    // a message while an earlier one is still on its way, and then misses it.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('chat_messages'))")
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO chat_messages
             (message_id, sender, sender_device, recipient, group_id, header, body)
         VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (message_id) DO NOTHING RETURNING id",
    )
    .bind(message_id.as_slice())
    .bind(&me)
    .bind(device)
    .bind(&friend)
    .bind(&group)
    .bind(header)
    .bind(body)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    let id = id.ok_or_else(|| error(StatusCode::CONFLICT, "that message was already sent"))?;
    state.chat.notify_waiters();
    Ok((StatusCode::CREATED, Json(Sent { id })))
}

#[derive(Debug, Deserialize)]
pub struct Read {
    #[serde(flatten)]
    place: Place,
    /// The newest message that was seen.
    id: i64,
}

/// `POST /v1/chat/read`: nobody else is told.
pub async fn read(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<Read>,
) -> ApiResult<StatusCode> {
    let me = user_bytes(&auth)?;
    let (friend, group) = request.place.find(&state, &me).await?;
    let conflict = if friend.is_some() {
        "(user_id, friend) WHERE friend IS NOT NULL"
    } else {
        "(user_id, group_id) WHERE group_id IS NOT NULL"
    };
    // Not past what exists, or messages to come would count as read.
    sqlx::query(&format!(
        "INSERT INTO chat_reads AS r (user_id, friend, group_id, last_id)
         VALUES ($1, $2, $3, LEAST($4, (SELECT COALESCE(MAX(id), 0) FROM chat_messages)))
         ON CONFLICT {conflict} DO UPDATE SET last_id = GREATEST(r.last_id, EXCLUDED.last_id)"
    ))
    .bind(&me)
    .bind(&friend)
    .bind(&group)
    .bind(request.id)
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct After {
    #[serde(default)]
    after: i64,
}

#[derive(Debug, Serialize)]
pub struct News {
    /// The id of the newest message in any of the account's chats.
    newest: i64,
    /// What friends' browsers sent to connect directly. Handed over once.
    signals: Vec<Signal>,
}

#[derive(Debug, Serialize)]
pub struct Signal {
    message_id: String,
    sender: String,
    sender_device: String,
    header: String,
    body: String,
}

#[derive(Debug, Deserialize)]
pub struct OutgoingSignal {
    friend: String,
    device: String,
    message_id: String,
    header: String,
    body: String,
}

/// `POST /v1/chat/signals`: pass something sealed to one device of a friend.
pub async fn signal(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<OutgoingSignal>,
) -> ApiResult<StatusCode> {
    let me = user_bytes(&auth)?;
    let sized = |text: &str| unhex(text).filter(|bytes| (1..=MAX_BODY).contains(&bytes.len()));
    let (Some(id), Some(header), Some(body), Some(to), Some(device)) = (
        unhex_array::<16>(&request.message_id),
        sized(&request.header),
        sized(&request.body),
        unhex(&request.device),
        unhex(&auth.device_id),
    ) else {
        return Err(error(StatusCode::BAD_REQUEST, "invalid signal"));
    };
    let place = Place {
        friend: Some(request.friend),
        group: None,
    };
    let (friend, _) = place.find(&state, &me).await?;
    let granted: f64 = sqlx::query_scalar("SELECT granted FROM rate_limit_take($1, 1, $2, 1)")
        .bind(format!("chat-signal:{}", auth.user_id))
        .bind(MESSAGES)
        .fetch_one(&state.pool)
        .await
        .map_err(database_error)?;
    if granted < 1.0 {
        return Err(error(StatusCode::TOO_MANY_REQUESTS, "too many signals"));
    }
    let passed = sqlx::query(
        "INSERT INTO chat_signals (recipient_device, signal_id, sender, sender_device, header, body)
         SELECT device_id, $3, $4, $5, $6, $7 FROM devices WHERE device_id = $1 AND user_id = $2",
    )
    .bind(to)
    .bind(&friend)
    .bind(id.as_slice())
    .bind(&me)
    .bind(device)
    .bind(header)
    .bind(body)
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    if passed.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "that device is gone"));
    }
    state.chat.notify_waiters();
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/chat/news?after=`: waits up to 20 seconds for a message newer than that, or
/// for a signal.
pub async fn news(
    auth: AuthDevice,
    State(state): State<AppState>,
    Query(request): Query<After>,
) -> ApiResult<Json<News>> {
    let me = user_bytes(&auth)?;
    let device = unhex(&auth.device_id).unwrap_or_default();
    let deadline = tokio::time::Instant::now() + POLL;
    loop {
        // Listen before looking, so nothing in between is missed.
        let notified = state.chat.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let newest: i64 = sqlx::query_scalar(&format!(
            "SELECT COALESCE(MAX(x.id), 0) FROM ({PLACES}) p
             CROSS JOIN LATERAL (SELECT m.id FROM chat_messages m
                 WHERE {IN_PLACE} ORDER BY m.id DESC LIMIT 1) x"
        ))
        .bind(&me)
        .fetch_one(&state.pool)
        .await
        .map_err(database_error)?;
        let mut rows = sqlx::query(
            "DELETE FROM chat_signals WHERE recipient_device = $1
             RETURNING id, signal_id, sender, sender_device, header, body, expires_at > now() AS fresh",
        )
        .bind(&device)
        .fetch_all(&state.pool)
        .await
        .map_err(database_error)?;
        rows.sort_by_key(|row| row.get::<i64, _>("id"));
        let signals: Vec<Signal> = rows
            .iter()
            .filter(|row| row.get("fresh"))
            .map(|row| {
                let text = |name: &str| hex(&row.get::<Vec<u8>, _>(name));
                Signal {
                    message_id: text("signal_id"),
                    sender: text("sender"),
                    sender_device: text("sender_device"),
                    header: text("header"),
                    body: text("body"),
                }
            })
            .collect();
        let now = tokio::time::Instant::now();
        if newest > request.after || !signals.is_empty() || now >= deadline {
            return Ok(Json(News { newest, signals }));
        }
        let _ = tokio::time::timeout_at(deadline.min(now + LOOK), notified).await;
    }
}
