//! Nearby sharing between browsers (ADR 0014).
//!
//! A web page cannot search the local network, so the server introduces browsers that
//! have the Nearby page open: those on the same internet connection, those that typed
//! the same room code, and those of one account or of mutual contacts. It passes sealed
//! messages between two that can see each other, with which they connect directly.
//! Files never pass through here.

use axum::{
    Extension, Json,
    extract::{ConnectInfo, FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::net::SocketAddr;
use std::time::Duration;

use crate::accounts::{AuthDevice, database_error, error, hex, unhex};
use crate::ratelimit::{self, Client};
use crate::{ApiError, AppState};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

/// How long a browser stays listed without asking for news.
const LIFE_SECONDS: i32 = 45;
const POLL: Duration = Duration::from_secs(20);
/// How often a poll looks for news from other server instances.
const LOOK: Duration = Duration::from_secs(3);
const MAX_PEERS: i64 = 100;
const MAX_KNOWN: usize = 2000;
const MAX_NAME_BYTES: usize = 128;
const MAX_MESSAGE_BYTES: usize = 32 * 1024;
const MAX_WAITING: i64 = 64;
/// Arrivals from one client address: this many at once, then one every ten seconds.
const ARRIVALS: f64 = 60.0;
const ARRIVAL_SECONDS: f64 = 10.0;

/// Whether `p` and `me` are devices of one account, each other's contacts, or of people
/// who agreed to exchange files (ADR 0015).
const KNOWN: &str = "(COALESCE((p.user_id = me.user_id AND p.device_id <> me.device_id)
    OR (p.device_id = ANY(me.known) AND me.device_id = ANY(p.known)), FALSE)
    OR COALESCE(c.state = 'accepted', FALSE))";
/// What there is between the accounts of `p` and `me`; at most one row.
const CONNECTION: &str = "LEFT JOIN connections c
    ON (c.asker = decode(me.user_id, 'hex') AND c.asked = decode(p.user_id, 'hex'))
    OR (c.asked = decode(me.user_id, 'hex') AND c.asker = decode(p.user_id, 'hex'))";

fn visible() -> String {
    format!(
        "p.peer_id <> me.peer_id AND p.expires_at > now()
         AND NOT is_blocked(decode(me.user_id, 'hex'), decode(p.user_id, 'hex'))
         AND (COALESCE(p.network = me.network, FALSE) OR COALESCE(p.room = me.room, FALSE)
              OR {KNOWN})"
    )
}

/// The account's device, when the request names one. A bad token is refused.
pub struct MaybeDevice(Option<AuthDevice>);

impl FromRequestParts<AppState> for MaybeDevice {
    type Rejection = (StatusCode, Json<ApiError>);

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        if !parts.headers.contains_key(header::AUTHORIZATION) {
            return Ok(Self(None));
        }
        AuthDevice::from_request_parts(parts, state)
            .await
            .map(|device| Self(Some(device)))
    }
}

/// A browser on the Nearby page, by the token it got when it arrived.
pub struct Peer {
    id: String,
}

impl FromRequestParts<AppState> for Peer {
    type Rejection = (StatusCode, Json<ApiError>);

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        let gone = || error(StatusCode::UNAUTHORIZED, "no longer nearby");
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .and_then(unhex)
            .filter(|token| token.len() == 32)
            .ok_or_else(gone)?;
        let id: Option<String> = sqlx::query_scalar(
            "SELECT peer_id FROM nearby_peers WHERE token_hash = $1 AND expires_at > now()",
        )
        .bind(blake3::hash(&token).as_bytes().as_slice())
        .fetch_optional(&state.pool)
        .await
        .map_err(database_error)?;
        id.map(|id| Self { id }).ok_or_else(gone)
    }
}

#[derive(Debug, Deserialize)]
pub struct Arrival {
    /// What people on the same network or in the same room see.
    name: String,
    /// An uncompressed P-256 point, in hex.
    public_key: String,
    /// Be seen by others on the same internet connection.
    #[serde(default)]
    network: bool,
    #[serde(default)]
    room: Option<String>,
    /// Device ids of this account's contacts.
    #[serde(default)]
    known: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Arrived {
    peer_id: String,
    token: String,
    /// Whether the server could tell which network the browser is on.
    network: bool,
    stun_urls: Vec<String>,
}

fn room_code(code: &str) -> bool {
    code.len() == 6
        && code
            .bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'9') && b != b'I' && b != b'O')
}

fn device_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// So many arrivals and changes of room, so that codes cannot be tried out.
async fn limit(state: &AppState, client: Option<&Extension<Client>>) -> ApiResult<()> {
    if let Some(Extension(Client(address))) = client {
        let granted: f64 = sqlx::query_scalar("SELECT granted FROM rate_limit_take($1, 1, $2, $3)")
            .bind(format!("nearby:{address}"))
            .bind(ARRIVALS)
            .bind(ARRIVAL_SECONDS)
            .fetch_one(&state.pool)
            .await
            .map_err(database_error)?;
        if granted < 1.0 {
            return Err(error(
                StatusCode::TOO_MANY_REQUESTS,
                "too many requests; try again later",
            ));
        }
    }
    Ok(())
}

/// Hashed with a key only the server has, so the table names no address or code.
fn group(state: &AppState, kind: &str, value: &str) -> Vec<u8> {
    blake3::keyed_hash(&state.url_key, format!("nearby:{kind}:{value}").as_bytes())
        .as_bytes()
        .to_vec()
}

/// `POST /v1/nearby`: appear to others, for as long as `news` is asked for.
pub async fn arrive(
    State(state): State<AppState>,
    MaybeDevice(device): MaybeDevice,
    client: Option<Extension<Client>>,
    connection: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(request): Json<Arrival>,
) -> ApiResult<(StatusCode, Json<Arrived>)> {
    let bad = |message| error(StatusCode::BAD_REQUEST, message);
    if device.is_none() && !state.guest_links {
        return Err(error(
            StatusCode::FORBIDDEN,
            "this server needs an account to share a file",
        ));
    }
    let name = request.name.trim();
    if name.is_empty() || name.len() > MAX_NAME_BYTES || name.chars().any(char::is_control) {
        return Err(bad("invalid name"));
    }
    if !unhex(&request.public_key).is_some_and(|key| key.len() == 65 && key[0] == 4) {
        return Err(bad("invalid public_key"));
    }
    if request.room.as_deref().is_some_and(|code| !room_code(code)) {
        return Err(bad("invalid room code"));
    }
    if request.known.len() > MAX_KNOWN || !request.known.iter().all(|id| device_id(id)) {
        return Err(bad("invalid known devices"));
    }
    limit(&state, client.as_ref()).await?;
    let network = request
        .network
        .then(|| {
            ratelimit::network(
                state.rate_limiter.as_ref(),
                &headers,
                connection.map(|Extension(ConnectInfo(address))| address.ip()),
            )
        })
        .flatten()
        .map(|address| group(&state, "network", &address.to_string()));
    let room = request
        .room
        .as_deref()
        .map(|code| group(&state, "room", code));
    // Contacts are only for a device that is signed in: it is what they would see.
    let known = if device.is_some() {
        request.known.as_slice()
    } else {
        &[]
    };
    let peer_id = hex(&crypto::random_key()[..16]);
    let token = crypto::random_key();
    sqlx::query(
        "INSERT INTO nearby_peers (peer_id, token_hash, name, public_key, network, room,
                                   user_id, device_id, known, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, now() + make_interval(secs => $10))",
    )
    .bind(&peer_id)
    .bind(blake3::hash(&token).as_bytes().as_slice())
    .bind(name)
    .bind(&request.public_key)
    .bind(&network)
    .bind(&room)
    .bind(device.as_ref().map(|device| &device.user_id))
    .bind(device.as_ref().map(|device| &device.device_id))
    .bind(known)
    .bind(f64::from(LIFE_SECONDS))
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    state.nearby.notify_waiters();
    Ok((
        StatusCode::CREATED,
        Json(Arrived {
            peer_id,
            token: hex(&token),
            network: network.is_some(),
            stun_urls: state.stun_urls.to_vec(),
        }),
    ))
}

#[derive(Debug, Deserialize)]
pub struct Room {
    #[serde(default)]
    room: Option<String>,
}

/// `POST /v1/nearby/room`: go to another room, or to none, and stay who one is. Browsers
/// that connect meet in a room of their own.
pub async fn change_room(
    peer: Peer,
    State(state): State<AppState>,
    client: Option<Extension<Client>>,
    Json(request): Json<Room>,
) -> ApiResult<StatusCode> {
    if request.room.as_deref().is_some_and(|code| !room_code(code)) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid room code"));
    }
    limit(&state, client.as_ref()).await?;
    sqlx::query("UPDATE nearby_peers SET room = $2 WHERE peer_id = $1")
        .bind(&peer.id)
        .bind(
            request
                .room
                .as_deref()
                .map(|code| group(&state, "room", code)),
        )
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    state.nearby.notify_waiters();
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /v1/nearby`: stop being seen.
pub async fn leave(peer: Peer, State(state): State<AppState>) -> ApiResult<StatusCode> {
    sqlx::query("DELETE FROM nearby_peers WHERE peer_id = $1")
        .bind(&peer.id)
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    state.nearby.notify_waiters();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct NewsRequest {
    /// The `version` of the last answer.
    #[serde(default)]
    version: String,
    /// Messages that arrived and can be dropped.
    #[serde(default)]
    got: Vec<i64>,
}

#[derive(Debug, Serialize)]
pub struct SeenPeer {
    peer_id: String,
    name: String,
    public_key: String,
    /// Set only for the account's own devices and for mutual contacts.
    device_id: Option<String>,
    /// The username of the account it is signed in to. Unlike `name`, it cannot be made up.
    username: Option<String>,
    /// The picture that account chose.
    avatar: Option<i16>,
    /// As in `GET /v1/people`: `friend`, `asked` or `asks`.
    friend: Option<String>,
    /// Whether the two are in the same room, as when one typed or scanned the other's code.
    by_code: bool,
}

#[derive(Debug, Serialize)]
pub struct Message {
    id: i64,
    from: String,
    body: String,
}

#[derive(Debug, Serialize)]
pub struct News {
    version: String,
    peers: Vec<SeenPeer>,
    messages: Vec<Message>,
}

/// `POST /v1/nearby/news`: who is there and what they sent. Waits up to 20 seconds for
/// something new. Asking is what keeps a browser listed.
pub async fn news(
    peer: Peer,
    State(state): State<AppState>,
    Json(request): Json<NewsRequest>,
) -> ApiResult<Json<News>> {
    sqlx::query(
        "UPDATE nearby_peers SET expires_at = now() + make_interval(secs => $2)
         WHERE peer_id = $1",
    )
    .bind(&peer.id)
    .bind(f64::from(LIFE_SECONDS))
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    if !request.got.is_empty() {
        sqlx::query("DELETE FROM nearby_messages WHERE recipient = $1 AND message_id = ANY($2)")
            .bind(&peer.id)
            .bind(&request.got)
            .execute(&state.pool)
            .await
            .map_err(database_error)?;
    }
    let deadline = tokio::time::Instant::now() + POLL;
    loop {
        // Listen before looking, so nothing in between is missed.
        let notified = state.nearby.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        // Messages first: whoever sent one is then sure to be among the peers.
        let messages: Vec<Message> = sqlx::query(
            "SELECT message_id, sender, body FROM nearby_messages
             WHERE recipient = $1 ORDER BY message_id",
        )
        .bind(&peer.id)
        .fetch_all(&state.pool)
        .await
        .map_err(database_error)?
        .into_iter()
        .map(|row| Message {
            id: row.get("message_id"),
            from: row.get("sender"),
            body: row.get("body"),
        })
        .collect();
        let peers: Vec<SeenPeer> = sqlx::query(&format!(
            "SELECT p.peer_id, p.name, p.public_key,
                    CASE WHEN {KNOWN} THEN p.device_id END AS device_id, l.username, a.avatar,
                    CASE WHEN c.state = 'accepted' THEN 'friend'
                         WHEN c.asker = decode(me.user_id, 'hex') THEN 'asked'
                         WHEN c.state = 'asked' THEN 'asks' END AS friend,
                    COALESCE(p.room = me.room, FALSE) AS by_code
             FROM nearby_peers me CROSS JOIN nearby_peers p {CONNECTION}
             LEFT JOIN logins l ON l.user_id = decode(p.user_id, 'hex')
             LEFT JOIN accounts a ON a.user_id = l.user_id
             WHERE me.peer_id = $1 AND {} ORDER BY p.peer_id LIMIT $2",
            visible()
        ))
        .bind(&peer.id)
        .bind(MAX_PEERS)
        .fetch_all(&state.pool)
        .await
        .map_err(database_error)?
        .into_iter()
        .map(|row| SeenPeer {
            peer_id: row.get("peer_id"),
            name: row.get("name"),
            public_key: row.get("public_key"),
            device_id: row.get("device_id"),
            username: row.get("username"),
            avatar: row.get("avatar"),
            friend: row.get("friend"),
            by_code: row.get("by_code"),
        })
        .collect();
        let mut hasher = blake3::Hasher::new();
        for one in &peers {
            hasher.update(one.peer_id.as_bytes());
            hasher.update(&[u8::from(one.by_code)]);
            for part in [&one.device_id, &one.username, &one.friend] {
                hasher.update(part.as_deref().unwrap_or("-").as_bytes());
                hasher.update(b" ");
            }
        }
        let version = hasher.finalize().to_hex()[..16].to_string();
        let now = tokio::time::Instant::now();
        if !messages.is_empty() || version != request.version || now >= deadline {
            return Ok(Json(News {
                version,
                peers,
                messages,
            }));
        }
        let _ = tokio::time::timeout_at(deadline.min(now + LOOK), notified).await;
    }
}

#[derive(Debug, Deserialize)]
pub struct Outgoing {
    to: String,
    /// Sealed by the sending browser.
    body: String,
}

/// `POST /v1/nearby/messages`: pass a message to a browser that this one can see.
pub async fn send(
    peer: Peer,
    State(state): State<AppState>,
    Json(request): Json<Outgoing>,
) -> ApiResult<StatusCode> {
    if request.body.is_empty() || request.body.len() > MAX_MESSAGE_BYTES {
        return Err(error(StatusCode::BAD_REQUEST, "invalid message"));
    }
    let waiting: Option<i64> = sqlx::query_scalar(&format!(
        "SELECT (SELECT COUNT(*) FROM nearby_messages WHERE recipient = p.peer_id)
         FROM nearby_peers me CROSS JOIN nearby_peers p {CONNECTION}
         WHERE me.peer_id = $1 AND p.peer_id = $2 AND {}",
        visible()
    ))
    .bind(&peer.id)
    .bind(&request.to)
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?;
    let gone = || error(StatusCode::NOT_FOUND, "that device is no longer nearby");
    if waiting.ok_or_else(gone)? >= MAX_WAITING {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "that device is busy; try again later",
        ));
    }
    // The other browser may leave in between.
    let stored = sqlx::query(
        "INSERT INTO nearby_messages (recipient, sender, body)
         SELECT peer_id, $2, $3 FROM nearby_peers WHERE peer_id = $1 FOR KEY SHARE",
    )
    .bind(&request.to)
    .bind(&peer.id)
    .bind(&request.body)
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    if stored.rows_affected() == 0 {
        return Err(gone());
    }
    state.nearby.notify_waiters();
    Ok(StatusCode::ACCEPTED)
}

#[cfg(test)]
mod tests {
    use super::room_code;

    #[test]
    fn room_codes_have_no_letters_that_look_like_numbers() {
        assert!(room_code("ABC234"));
        for bad in [
            "", "ABC23", "ABC2345", "abc234", "ABCI23", "ABCO23", "ABC123", "ABC 23",
        ] {
            assert!(!room_code(bad), "{bad}");
        }
    }
}
