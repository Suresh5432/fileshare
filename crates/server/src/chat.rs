//! Messages between friends and in groups (ADR 0017).
//!
//! A message is sealed in the browser like a file for a mailbox: a signed header with
//! the key for each device that may read it, and one encrypted body. The server sees who
//! wrote where and when, never what. Files themselves go through the mailbox; a message
//! only refers to them.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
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
/// Whether message `m` belongs to chat `p` of account `$1`, which did not delete it for
/// itself.
const IN_PLACE: &str =
    "(NOT EXISTS (SELECT 1 FROM chat_hidden h WHERE h.user_id = $1 AND h.id = m.id)
     AND (m.group_id = p.group_id OR (m.group_id IS NULL
     AND LEAST(m.sender, m.recipient) = LEAST($1, p.friend)
     AND GREATEST(m.sender, m.recipient) = GREATEST($1, p.friend))))";
/// What is read of a message `m`.
const MESSAGE: &str = "m.id, m.message_id, m.sender, m.sender_device, m.header, m.body,
     m.seal_id, m.deleted, EXTRACT(EPOCH FROM m.sent_at)::BIGINT AS sent_at,
     (SELECT json_agg(json_build_object('message_id', encode(c.seal_id, 'hex'),
             'sender', encode(c.user_id, 'hex'), 'sender_device', encode(c.sender_device, 'hex'),
             'header', encode(c.header, 'hex'), 'body', encode(c.body, 'hex'))
         ORDER BY c.reacted_at, c.user_id)
      FROM chat_reactions c WHERE c.id = m.id)::TEXT AS reactions";

/// How far everyone else in chat `p` of account `$1` has read, 0 if one of them, or the
/// account itself, does not show it.
const SEEN: &str = "COALESCE((SELECT MIN(CASE WHEN a.shows_seen THEN COALESCE(o.last_id, 0) ELSE 0 END)
         FROM accounts a LEFT JOIN chat_reads o
             ON o.user_id = a.user_id AND (o.friend = $1 AND p.friend IS NOT NULL OR o.group_id = p.group_id)
         WHERE (SELECT shows_seen FROM accounts WHERE user_id = $1)
             AND (a.user_id = p.friend OR a.user_id IN (SELECT g.user_id FROM share_group_members g
                 WHERE g.group_id = p.group_id AND g.accepted AND g.user_id <> $1))), 0)";

/// How long an account stays online after saying so, in seconds.
const ONLINE: f64 = 45.0;
/// Until when the friend of chat `p` of account `$1` is or was online, if both show it.
const ONLINE_UNTIL: &str =
    "(SELECT f.online_until FROM accounts f JOIN accounts i ON i.user_id = $1
         WHERE f.user_id = p.friend AND f.shows_online AND i.shows_online
             AND NOT is_blocked($1, p.friend))";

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
    /// Everyone else has read up to the message with this id, as far as they show it.
    seen: i64,
    /// Whether the friend is online.
    online: bool,
    /// When they last were, in seconds since 1970, if they show it.
    last_online: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Chats {
    chats: Vec<Chat>,
    /// Whether this account shows others how far it has read, and is shown the same.
    shows_seen: bool,
    /// The same for when it is online.
    shows_online: bool,
    /// What helps two browsers find a direct way to each other.
    stun_urls: Vec<String>,
}

/// `GET /v1/chat`: every chat, with how much of it is unread.
pub async fn list(auth: AuthDevice, State(state): State<AppState>) -> ApiResult<Json<Chats>> {
    let me = user_bytes(&auth)?;
    let (shows_seen, shows_online): (bool, bool) =
        sqlx::query_as("SELECT shows_seen, shows_online FROM accounts WHERE user_id = $1")
            .bind(&me)
            .fetch_one(&state.pool)
            .await
            .map_err(database_error)?;
    let chats = sqlx::query(&format!(
        "SELECT p.friend, p.group_id, x.*, {SEEN} AS seen,
                COALESCE(o.until > now(), FALSE) AS online,
                EXTRACT(EPOCH FROM CASE WHEN o.until > now() THEN now() ELSE o.until END)::BIGINT
                    AS last_online,
                (SELECT COUNT(*) FROM (SELECT 1 FROM chat_messages m
                     WHERE {IN_PLACE} AND m.sender <> $1 AND NOT m.deleted AND m.id > COALESCE(r.last_id, 0)
                     LIMIT 100) q) AS unread
         FROM ({PLACES}) p
         LEFT JOIN LATERAL (SELECT {ONLINE_UNTIL} AS until) o ON TRUE
         LEFT JOIN chat_reads r
             ON r.user_id = $1 AND (r.friend = p.friend OR r.group_id = p.group_id)
         LEFT JOIN LATERAL (SELECT {MESSAGE} FROM chat_messages m
             WHERE {IN_PLACE} AND m.id > COALESCE(r.from_id, 0)
             ORDER BY m.id DESC LIMIT 1) x ON TRUE"
    ))
    .bind(&me)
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
            seen: row.get("seen"),
            online: row.get("online"),
            last_online: row.get("last_online"),
        }
    })
    .collect();
    Ok(Json(Chats {
        chats,
        shows_seen,
        shows_online,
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
    /// Once edited: the id that `header` and `body` are sealed under.
    seal_id: Option<String>,
    /// Deleted for everyone, so `header` and `body` are empty.
    deleted: bool,
    /// Each sealed as a message is, with its own id.
    reactions: serde_json::Value,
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
            seal_id: row.get::<Option<Vec<u8>>, _>("seal_id").map(|id| hex(&id)),
            deleted: row.get("deleted"),
            reactions: row
                .get::<Option<String>, _>("reactions")
                .and_then(|list| serde_json::from_str(&list).ok())
                .unwrap_or_else(|| serde_json::json!([])),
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

fn sized(text: &str, most: usize) -> Option<Vec<u8>> {
    unhex(text).filter(|bytes| !bytes.is_empty() && bytes.len() <= most)
}

/// Refuse who is not the admin of a group where only the admin writes.
async fn may_write(state: &AppState, me: &[u8], group: Option<&[u8]>) -> ApiResult<()> {
    let silent: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM share_groups
             WHERE group_id = $1 AND admin_only AND owner <> $2)",
    )
    .bind(group)
    .bind(me)
    .fetch_one(&state.pool)
    .await
    .map_err(database_error)?;
    if silent {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only the admin can send messages in this group",
        ));
    }
    Ok(())
}

/// Refuse when one of two friends blocked the other.
async fn may_reach(state: &AppState, me: &[u8], friend: Option<&[u8]>) -> ApiResult<()> {
    let blocked: bool = sqlx::query_scalar("SELECT is_blocked($1, $2)")
        .bind(me)
        .bind(friend)
        .fetch_one(&state.pool)
        .await
        .map_err(database_error)?;
    if blocked {
        return Err(error(
            StatusCode::FORBIDDEN,
            "you cannot send messages to this person",
        ));
    }
    Ok(())
}

/// Take from what an account may send at once.
async fn count(state: &AppState, auth: &AuthDevice) -> ApiResult<()> {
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
    Ok(())
}

/// Hold the messages of all chats until the transaction ends.
async fn hold(transaction: &mut Transaction<'_, Postgres>) -> ApiResult<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('chat_messages'))")
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
    Ok(())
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

/// Wake the phones of these accounts to look for news, unless they blocked `from`. Once for
/// however much waits, and without saying what it is. Best effort: a phone also looks by
/// itself every now and then.
pub(crate) async fn wake(state: &AppState, from: &[u8], accounts: &[Vec<u8>]) {
    let woken = sqlx::query(
        r#"INSERT INTO push_notifications (device_id, kind, payload)
           SELECT d.device_id, 'chat', '{}'::jsonb
           FROM devices d JOIN push_registrations p ON p.device_id = d.device_id
           WHERE d.user_id = ANY($1) AND d.revoked_at IS NULL AND NOT is_blocked(d.user_id, $2)
             -- Signed out there, though its key stays in the account.
             AND NOT EXISTS (
               SELECT 1 FROM logins l WHERE l.key_device = d.device_id AND l.parked)
             AND NOT EXISTS (
               SELECT 1 FROM push_notifications n
               WHERE n.device_id = d.device_id AND n.kind = 'chat'
                 AND n.delivered_at IS NULL AND n.abandoned_at IS NULL)"#,
    )
    .bind(accounts)
    .bind(from)
    .execute(&state.pool)
    .await;
    if let Err(cause) = woken {
        tracing::warn!(%cause, "could not queue a wake-up for a chat");
    }
}

/// `POST /v1/chat/messages`.
pub async fn send(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<Outgoing>,
) -> ApiResult<(StatusCode, Json<Sent>)> {
    let me = user_bytes(&auth)?;
    let (Some(message_id), Some(header), Some(body), Some(device)) = (
        unhex_array::<16>(&request.message_id),
        sized(&request.header, MAX_HEADER),
        sized(&request.body, MAX_BODY),
        unhex(&auth.device_id),
    ) else {
        return Err(error(StatusCode::BAD_REQUEST, "invalid message"));
    };
    let (friend, group) = request.place.find(&state, &me).await?;
    may_reach(&state, &me, friend.as_deref()).await?;
    may_write(&state, &me, group.as_deref()).await?;
    count(&state, &auth).await?;
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    // Ids are given out before a transaction ends. One at a time, so that nobody hears of
    // a message while an earlier one is still on its way, and then misses it.
    hold(&mut transaction).await?;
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
    let readers: Vec<Vec<u8>> = match (friend, &group) {
        (Some(friend), _) => vec![friend],
        (None, group) => sqlx::query_scalar(
            "SELECT user_id FROM share_group_members
             WHERE group_id = $1 AND accepted AND user_id <> $2",
        )
        .bind(group)
        .bind(&me)
        .fetch_all(&state.pool)
        .await
        .unwrap_or_default(),
    };
    wake(&state, &me, &readers).await;
    Ok((StatusCode::CREATED, Json(Sent { id })))
}

/// A message in one of the account's chats, as far as it can see it.
struct Known {
    id: i64,
    mine: bool,
    deleted: bool,
    friend: Option<Vec<u8>>,
    group: Option<Vec<u8>>,
}

async fn known(state: &AppState, me: &[u8], message_id: &str) -> ApiResult<Known> {
    let message_id = unhex_array::<16>(message_id)
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid message_id"))?;
    sqlx::query(&format!(
        "SELECT m.id, m.sender = $1 AS mine, m.deleted, p.friend, p.group_id
         FROM chat_messages m JOIN ({PLACES}) p ON {IN_PLACE}
         LEFT JOIN chat_reads r
             ON r.user_id = $1 AND (r.friend = p.friend OR r.group_id = p.group_id)
         WHERE m.message_id = $2 AND m.id > COALESCE(r.from_id, 0)"
    ))
    .bind(me)
    .bind(message_id.as_slice())
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?
    .map(|row| Known {
        id: row.get("id"),
        mine: row.get("mine"),
        deleted: row.get("deleted"),
        friend: row.get("friend"),
        group: row.get("group_id"),
    })
    .ok_or_else(gone)
}

fn gone() -> (StatusCode, Json<ApiError>) {
    error(StatusCode::NOT_FOUND, "that message no longer exists")
}

impl Known {
    /// Only one's own can be changed for others.
    fn own(self) -> ApiResult<Self> {
        if self.deleted {
            return Err(gone());
        }
        if !self.mine {
            return Err(error(StatusCode::FORBIDDEN, "that message is not yours"));
        }
        Ok(self)
    }

    /// Have the open pages of everyone in the chat look again, once the transaction ends.
    async fn tell(&self, transaction: &mut Transaction<'_, Postgres>, me: &[u8]) -> ApiResult<()> {
        sqlx::query(
            "UPDATE accounts SET chat_changes = chat_changes + 1
             WHERE user_id = $1 OR user_id = $2 OR user_id IN (
                 SELECT user_id FROM share_group_members WHERE group_id = $3 AND accepted)",
        )
        .bind(me)
        .bind(&self.friend)
        .bind(&self.group)
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
        Ok(())
    }
}

/// Something sealed that belongs to a message, under an id of its own.
#[derive(Debug, Deserialize)]
pub struct Seal {
    message_id: String,
    header: String,
    body: String,
}

impl Seal {
    /// The id, header and body.
    fn read(&self) -> ApiResult<(Vec<u8>, Vec<u8>, Vec<u8>)> {
        match (
            unhex_array::<16>(&self.message_id),
            sized(&self.header, MAX_HEADER),
            sized(&self.body, MAX_BODY),
        ) {
            (Some(id), Some(header), Some(body)) => Ok((id.to_vec(), header, body)),
            _ => Err(error(StatusCode::BAD_REQUEST, "invalid message")),
        }
    }
}

/// `PUT /v1/chat/messages/{message_id}`: put something else in its place.
pub async fn edit(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(message_id): Path<String>,
    Json(request): Json<Seal>,
) -> ApiResult<StatusCode> {
    let me = user_bytes(&auth)?;
    let (seal_id, header, body) = request.read()?;
    let message = known(&state, &me, &message_id).await?.own()?;
    may_reach(&state, &me, message.friend.as_deref()).await?;
    may_write(&state, &me, message.group.as_deref()).await?;
    count(&state, &auth).await?;
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    hold(&mut transaction).await?;
    let edited = sqlx::query(
        "UPDATE chat_messages SET seal_id = $2, sender_device = $3, header = $4, body = $5
         WHERE id = $1 AND NOT deleted",
    )
    .bind(message.id)
    .bind(seal_id)
    .bind(unhex(&auth.device_id))
    .bind(header)
    .bind(body)
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    if edited.rows_affected() == 0 {
        return Err(gone());
    }
    message.tell(&mut transaction, &me).await?;
    transaction.commit().await.map_err(database_error)?;
    state.chat.notify_waiters();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct Whose {
    #[serde(default)]
    everyone: bool,
}

/// `DELETE /v1/chat/messages/{message_id}`: for this account only, or with
/// `?everyone=true`, if it wrote it, for all.
pub async fn remove(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(message_id): Path<String>,
    Query(whose): Query<Whose>,
) -> ApiResult<StatusCode> {
    let me = user_bytes(&auth)?;
    let mut message = known(&state, &me, &message_id).await?;
    if whose.everyone {
        message = message.own()?;
    }
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    hold(&mut transaction).await?;
    if whose.everyone {
        sqlx::query("DELETE FROM chat_reactions WHERE id = $1")
            .bind(message.id)
            .execute(&mut *transaction)
            .await
            .map_err(database_error)?;
        sqlx::query(
            "UPDATE chat_messages SET deleted = TRUE, seal_id = NULL, header = '', body = ''
             WHERE id = $1",
        )
        .bind(message.id)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        message.tell(&mut transaction, &me).await?;
    } else {
        sqlx::query("INSERT INTO chat_hidden (user_id, id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(&me)
            .bind(message.id)
            .execute(&mut *transaction)
            .await
            .map_err(database_error)?;
        // The account's other browsers.
        let only_me = Known {
            friend: None,
            group: None,
            ..message
        };
        only_me.tell(&mut transaction, &me).await?;
    }
    transaction.commit().await.map_err(database_error)?;
    state.chat.notify_waiters();
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /v1/chat/messages/{message_id}/reaction`: this account's, in place of the one it
/// had. Also where only the admin writes.
pub async fn react(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(message_id): Path<String>,
    Json(request): Json<Seal>,
) -> ApiResult<StatusCode> {
    let me = user_bytes(&auth)?;
    let (seal_id, header, body) = request.read()?;
    let message = known(&state, &me, &message_id).await?;
    may_reach(&state, &me, message.friend.as_deref()).await?;
    count(&state, &auth).await?;
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    hold(&mut transaction).await?;
    let reacted = sqlx::query(
        "INSERT INTO chat_reactions (id, user_id, seal_id, sender_device, header, body)
         SELECT id, $2, $3, $4, $5, $6 FROM chat_messages WHERE id = $1 AND NOT deleted
         ON CONFLICT (id, user_id) DO UPDATE SET seal_id = EXCLUDED.seal_id,
             sender_device = EXCLUDED.sender_device, header = EXCLUDED.header,
             body = EXCLUDED.body, reacted_at = now()",
    )
    .bind(message.id)
    .bind(&me)
    .bind(seal_id)
    .bind(unhex(&auth.device_id))
    .bind(header)
    .bind(body)
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    if reacted.rows_affected() == 0 {
        return Err(gone());
    }
    message.tell(&mut transaction, &me).await?;
    transaction.commit().await.map_err(database_error)?;
    state.chat.notify_waiters();
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /v1/chat/messages/{message_id}/reaction`.
pub async fn unreact(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(message_id): Path<String>,
) -> ApiResult<StatusCode> {
    let me = user_bytes(&auth)?;
    let message = known(&state, &me, &message_id).await?;
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    hold(&mut transaction).await?;
    sqlx::query("DELETE FROM chat_reactions WHERE id = $1 AND user_id = $2")
        .bind(message.id)
        .bind(&me)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    message.tell(&mut transaction, &me).await?;
    transaction.commit().await.map_err(database_error)?;
    state.chat.notify_waiters();
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/chat/clear`: this account no longer sees what was written so far. The others
/// keep it.
pub async fn clear(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(place): Json<Place>,
) -> ApiResult<StatusCode> {
    let me = user_bytes(&auth)?;
    let (friend, group) = place.find(&state, &me).await?;
    let conflict = if friend.is_some() {
        "(user_id, friend) WHERE friend IS NOT NULL"
    } else {
        "(user_id, group_id) WHERE group_id IS NOT NULL"
    };
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    hold(&mut transaction).await?;
    sqlx::query(&format!(
        "INSERT INTO chat_reads (user_id, friend, group_id, from_id, last_id)
         SELECT $1, $2, $3, newest, newest
         FROM (SELECT COALESCE(MAX(id), 0) AS newest FROM chat_messages) m
         ON CONFLICT {conflict}
         DO UPDATE SET from_id = EXCLUDED.from_id, last_id = EXCLUDED.last_id"
    ))
    .bind(&me)
    .bind(&friend)
    .bind(&group)
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    sqlx::query("UPDATE accounts SET chat_changes = chat_changes + 1 WHERE user_id = $1")
        .bind(&me)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    state.chat.notify_waiters();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct Read {
    #[serde(flatten)]
    place: Place,
    /// The newest message that was seen.
    id: i64,
}

/// `POST /v1/chat/read`: the others in the chat are told, unless the account hides it.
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
    let further = sqlx::query(&format!(
        "INSERT INTO chat_reads AS r (user_id, friend, group_id, last_id)
         VALUES ($1, $2, $3, LEAST($4, (SELECT COALESCE(MAX(id), 0) FROM chat_messages)))
         ON CONFLICT {conflict} DO UPDATE SET last_id = EXCLUDED.last_id
             WHERE r.last_id < EXCLUDED.last_id"
    ))
    .bind(&me)
    .bind(&friend)
    .bind(&group)
    .bind(request.id)
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    if further.rows_affected() > 0 {
        state.chat.notify_waiters();
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct Shown {
    seen: Option<bool>,
    online: Option<bool>,
}

/// `PUT /v1/chat/shown`: whether others see how far this account has read, and whether
/// friends see when it is online.
pub async fn set_shown(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<Shown>,
) -> ApiResult<StatusCode> {
    sqlx::query(
        "UPDATE accounts SET shows_seen = COALESCE($2, shows_seen),
             shows_online = COALESCE($3, shows_online) WHERE user_id = $1",
    )
    .bind(user_bytes(&auth)?)
    .bind(request.seen)
    .bind(request.online)
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    state.chat.notify_waiters();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct Here {
    here: bool,
}

/// `POST /v1/chat/here`: the page is on a screen, which has to be said again within
/// `ONLINE` seconds, or no longer is.
pub async fn here(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<Here>,
) -> ApiResult<StatusCode> {
    let was: Option<bool> = sqlx::query_scalar(
        "UPDATE accounts a SET online_until = now() + make_interval(secs => $2)
         FROM (SELECT user_id, online_until > now() AS online FROM accounts
               WHERE user_id = $1 FOR UPDATE) old
         WHERE a.user_id = old.user_id RETURNING old.online",
    )
    .bind(user_bytes(&auth)?)
    .bind(if request.here { ONLINE } else { 0.0 })
    .fetch_one(&state.pool)
    .await
    .map_err(database_error)?;
    if was.unwrap_or(false) != request.here {
        state.chat.notify_waiters();
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct After {
    #[serde(default)]
    after: i64,
    /// The `mark` of the last answer, to also hear when that changes.
    mark: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct News {
    /// The id of the newest message in any of the account's chats.
    newest: i64,
    /// Changes when others have read further in any of them, or a friend comes or goes. What
    /// follows its last "-" does when a message was edited, deleted or reacted to.
    mark: String,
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
    may_reach(&state, &me, friend.as_deref()).await?;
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

/// `GET /v1/chat/news?after=`: waits up to 20 seconds for a message newer than that, for
/// a signal, or for a change of `mark`.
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
        let (newest, mark): (i64, String) = sqlx::query_as(&format!(
            "SELECT COALESCE(MAX(x.id), 0), COALESCE(SUM({SEEN}), 0) || '-'
                 || md5(COALESCE(string_agg(encode(p.friend, 'hex'), '' ORDER BY p.friend)
                     FILTER (WHERE {ONLINE_UNTIL} > now()), ''))
                 || '-' || (SELECT chat_changes FROM accounts WHERE user_id = $1)
             FROM ({PLACES}) p
             LEFT JOIN LATERAL (SELECT m.id FROM chat_messages m
                 WHERE {IN_PLACE} ORDER BY m.id DESC LIMIT 1) x ON TRUE"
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
        let changed = request.mark.as_ref().is_some_and(|known| *known != mark);
        if newest > request.after || changed || !signals.is_empty() || now >= deadline {
            return Ok(Json(News {
                newest,
                mark,
                signals,
            }));
        }
        let _ = tokio::time::timeout_at(deadline.min(now + LOOK), notified).await;
    }
}
