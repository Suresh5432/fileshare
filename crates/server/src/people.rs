//! People who agreed to exchange files, and groups of them (ADR 0015).
//!
//! A person is asked by username or email address and has to accept. A group's owner
//! invites people they are connected to, who accept too; its members can then send
//! files to one another. Files themselves go through the mailbox, sealed to the
//! recipients' devices: nothing here gives access to one.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Row, Transaction};
use std::collections::BTreeMap;

use crate::accounts::{AuthDevice, database_error, error, hex, unhex_array};
use crate::{ApiError, AppState};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

const MAX_CONNECTIONS: i64 = 500;
const MAX_OWNED_GROUPS: i64 = 50;
/// People in a group, its owner included.
const MAX_MEMBERS: i64 = 20;
const MAX_GROUP_NAME: usize = 60;
/// Requests and invitations from one account: this many at once, regained over a day.
const ASKS: f64 = 50.0;
const ASK_SECONDS: f64 = 86_400.0 / ASKS;

fn me(auth: &AuthDevice) -> ApiResult<[u8; 32]> {
    user(&auth.user_id)
}

fn user(id: &str) -> ApiResult<[u8; 32]> {
    unhex_array(id).ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid user_id"))
}

fn group(id: &str) -> ApiResult<[u8; 16]> {
    unhex_array(id).ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid group_id"))
}

fn no_group() -> (StatusCode, Json<ApiError>) {
    error(StatusCode::NOT_FOUND, "that group no longer exists")
}

#[derive(Debug, Serialize)]
pub struct Person {
    user_id: String,
    /// Missing for an account without a password.
    username: Option<String>,
    /// The picture they chose (`profile.rs`).
    avatar: Option<i16>,
    /// `friend`, `asked` (by this account) or `asks` (this account).
    state: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Member {
    user_id: String,
    username: Option<String>,
    avatar: Option<i16>,
    accepted: bool,
}

#[derive(Debug, Serialize)]
pub struct Group {
    group_id: String,
    name: String,
    owner: String,
    /// Whether this account accepted the invitation.
    accepted: bool,
    members: Vec<Member>,
}

#[derive(Debug, Serialize)]
pub struct People {
    people: Vec<Person>,
    groups: Vec<Group>,
}

/// `GET /v1/people`: this account's connections, requests, groups and invitations.
pub async fn list(auth: AuthDevice, State(state): State<AppState>) -> ApiResult<Json<People>> {
    let me = me(&auth)?;
    let people = sqlx::query(
        "SELECT o.user_id, l.username, a.avatar, o.kind FROM (
             SELECT CASE WHEN asker = $1 THEN asked ELSE asker END AS user_id,
                    CASE WHEN state = 'accepted' THEN 'friend'
                         WHEN asker = $1 THEN 'asked' ELSE 'asks' END AS kind
             FROM connections
             WHERE asker = $1 OR (asked = $1 AND state <> 'declined')) o
         JOIN accounts a ON a.user_id = o.user_id
         LEFT JOIN logins l ON l.user_id = o.user_id
         ORDER BY l.username, o.user_id",
    )
    .bind(me.as_slice())
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?
    .iter()
    .map(|row| Person {
        user_id: hex(&row.get::<Vec<u8>, _>("user_id")),
        username: row.get("username"),
        avatar: row.get("avatar"),
        state: match row.get::<&str, _>("kind") {
            "friend" => "friend",
            "asked" => "asked",
            _ => "asks",
        },
    })
    .collect();
    let rows = sqlx::query(
        "SELECT g.group_id, g.name, g.owner, mine.accepted AS mine,
                m.user_id, m.accepted, l.username, a.avatar
         FROM share_group_members mine
         JOIN share_groups g ON g.group_id = mine.group_id
         JOIN share_group_members m ON m.group_id = g.group_id
         JOIN accounts a ON a.user_id = m.user_id
         LEFT JOIN logins l ON l.user_id = m.user_id
         WHERE mine.user_id = $1
         ORDER BY g.name, g.group_id, l.username, m.user_id",
    )
    .bind(me.as_slice())
    .fetch_all(&state.pool)
    .await
    .map_err(database_error)?;
    let mut groups: Vec<Group> = Vec::new();
    let mut places: BTreeMap<String, usize> = BTreeMap::new();
    for row in &rows {
        let group_id = hex(&row.get::<Vec<u8>, _>("group_id"));
        let place = *places.entry(group_id.clone()).or_insert_with(|| {
            groups.push(Group {
                group_id,
                name: row.get("name"),
                owner: hex(&row.get::<Vec<u8>, _>("owner")),
                accepted: row.get("mine"),
                members: Vec::new(),
            });
            groups.len() - 1
        });
        groups[place].members.push(Member {
            user_id: hex(&row.get::<Vec<u8>, _>("user_id")),
            username: row.get("username"),
            avatar: row.get("avatar"),
            accepted: row.get("accepted"),
        });
    }
    Ok(Json(People { people, groups }))
}

/// Take from the account's daily requests. Rolled back with the transaction.
async fn count_asks(
    transaction: &mut Transaction<'_, Postgres>,
    auth: &AuthDevice,
    want: usize,
) -> ApiResult<()> {
    let want = want as f64;
    let granted: f64 = sqlx::query_scalar("SELECT granted FROM rate_limit_take($1, $2, $3, $4)")
        .bind(format!("people:{}", auth.user_id))
        .bind(want)
        .bind(ASKS)
        .bind(ASK_SECONDS)
        .fetch_one(&mut **transaction)
        .await
        .map_err(database_error)?;
    if granted < want {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "you have asked many people today; try again tomorrow",
        ));
    }
    Ok(())
}

/// Hold `name` for this transaction, so that limits are counted one request at a time.
async fn lock(transaction: &mut Transaction<'_, Postgres>, name: String) -> ApiResult<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(name)
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct AskRequest {
    /// A username or an email address.
    name: String,
}

#[derive(Debug, Serialize)]
pub struct Asked {
    user_id: String,
    username: String,
    /// `asked`, or `friend` when the other person had asked already.
    state: &'static str,
}

/// `POST /v1/people`: ask someone to connect.
pub async fn ask(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<AskRequest>,
) -> ApiResult<Json<Asked>> {
    let me = me(&auth)?;
    let name = request.name.trim().to_lowercase();
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    let has_name: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM logins WHERE user_id = $1)")
            .bind(me.as_slice())
            .fetch_one(&mut *transaction)
            .await
            .map_err(database_error)?;
    if !has_name {
        return Err(error(
            StatusCode::CONFLICT,
            "choose a username and password first, so people can tell who is asking",
        ));
    }
    lock(&mut transaction, format!("people:{}", auth.user_id)).await?;
    count_asks(&mut transaction, &auth, 1).await?;
    let found =
        sqlx::query("SELECT user_id, username FROM logins WHERE username = $1 OR contact = $1")
            .bind(&name)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(database_error)?;
    let Some(found) = found else {
        // Keep the count: guessing names costs as much as asking.
        transaction.commit().await.map_err(database_error)?;
        return Err(error(
            StatusCode::NOT_FOUND,
            "nobody has that username or email address",
        ));
    };
    let them: Vec<u8> = found.get("user_id");
    if them == me {
        return Err(error(StatusCode::BAD_REQUEST, "that is you"));
    }
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM connections WHERE asker = $1 OR asked = $1")
            .bind(me.as_slice())
            .fetch_one(&mut *transaction)
            .await
            .map_err(database_error)?;
    if count >= MAX_CONNECTIONS {
        return Err(error(StatusCode::CONFLICT, "you have too many people"));
    }
    // Asking someone who asked first, even if declined then, is accepting.
    let accepted =
        sqlx::query("UPDATE connections SET state = 'accepted' WHERE asker = $2 AND asked = $1")
            .bind(me.as_slice())
            .bind(&them)
            .execute(&mut *transaction)
            .await
            .map_err(database_error)?
            .rows_affected()
            > 0;
    if !accepted {
        sqlx::query(
            "INSERT INTO connections (asker, asked) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(me.as_slice())
        .bind(&them)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    }
    let connected: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM connections WHERE state = 'accepted'
                        AND ((asker = $1 AND asked = $2) OR (asker = $2 AND asked = $1)))",
    )
    .bind(me.as_slice())
    .bind(&them)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    Ok(Json(Asked {
        user_id: hex(&them),
        username: found.get("username"),
        state: if connected { "friend" } else { "asked" },
    }))
}

/// `POST /v1/people/{user_id}/accept`.
pub async fn accept(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(user_id): Path<String>,
) -> ApiResult<StatusCode> {
    let changed = sqlx::query(
        "UPDATE connections SET state = 'accepted'
         WHERE asker = $2 AND asked = $1 AND state <> 'declined'",
    )
    .bind(me(&auth)?.as_slice())
    .bind(user(&user_id)?.as_slice())
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    if changed.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "that request was withdrawn"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /v1/people/{user_id}`: decline a request, withdraw one, or disconnect.
pub async fn remove(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(user_id): Path<String>,
) -> ApiResult<StatusCode> {
    let (me, them) = (me(&auth)?, user(&user_id)?);
    // Declining is remembered, so that asking again does not bring the request back.
    let declined = sqlx::query(
        "UPDATE connections SET state = 'declined'
         WHERE asker = $2 AND asked = $1 AND state = 'asked'",
    )
    .bind(me.as_slice())
    .bind(them.as_slice())
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    if declined.rows_affected() == 0 {
        // What was declined stays: withdrawing would tell, and would let them ask anew.
        let mut transaction = state.pool.begin().await.map_err(database_error)?;
        let ended = sqlx::query(
            "DELETE FROM connections
             WHERE state <> 'declined'
               AND ((asker = $1 AND asked = $2) OR (asker = $2 AND asked = $1))",
        )
        .bind(me.as_slice())
        .bind(them.as_slice())
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        if ended.rows_affected() > 0 {
            // Their chat ends with it.
            for query in [
                "DELETE FROM chat_messages WHERE group_id IS NULL
                 AND LEAST(sender, recipient) = LEAST($1::BYTEA, $2)
                 AND GREATEST(sender, recipient) = GREATEST($1::BYTEA, $2)",
                "DELETE FROM chat_reads
                 WHERE (user_id = $1 AND friend = $2) OR (user_id = $2 AND friend = $1)",
            ] {
                sqlx::query(query)
                    .bind(me.as_slice())
                    .bind(them.as_slice())
                    .execute(&mut *transaction)
                    .await
                    .map_err(database_error)?;
            }
        }
        transaction.commit().await.map_err(database_error)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct NewGroup {
    name: String,
    /// User ids of people this account is connected to.
    members: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct GroupCreated {
    group_id: String,
}

/// Invite connected people to a group of `owner`, whose row the transaction holds.
async fn invite(
    transaction: &mut Transaction<'_, Postgres>,
    auth: &AuthDevice,
    group_id: &[u8],
    members: &[String],
) -> ApiResult<()> {
    let mut wanted = members
        .iter()
        .map(|id| user(id).map(|id| id.to_vec()))
        .collect::<ApiResult<Vec<_>>>()?;
    wanted.sort();
    wanted.dedup();
    if wanted.len() as i64 >= MAX_MEMBERS {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "a group holds up to 20 people",
        ));
    }
    count_asks(transaction, auth, wanted.len()).await?;
    let connected: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM connections WHERE state = 'accepted'
         AND ((asker = $1 AND asked = ANY($2)) OR (asked = $1 AND asker = ANY($2)))",
    )
    .bind(me(auth)?.as_slice())
    .bind(&wanted)
    .fetch_one(&mut **transaction)
    .await
    .map_err(database_error)?;
    if connected != wanted.len() as i64 {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only people who accepted your request can be invited",
        ));
    }
    sqlx::query(
        "INSERT INTO share_group_members (group_id, user_id)
         SELECT $1, unnest($2::BYTEA[]) ON CONFLICT DO NOTHING",
    )
    .bind(group_id)
    .bind(&wanted)
    .execute(&mut **transaction)
    .await
    .map_err(database_error)?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM share_group_members WHERE group_id = $1")
            .bind(group_id)
            .fetch_one(&mut **transaction)
            .await
            .map_err(database_error)?;
    if count > MAX_MEMBERS {
        return Err(error(StatusCode::CONFLICT, "a group holds up to 20 people"));
    }
    Ok(())
}

/// `POST /v1/groups`: start a group and invite people to it.
pub async fn create_group(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<NewGroup>,
) -> ApiResult<(StatusCode, Json<GroupCreated>)> {
    let me = me(&auth)?;
    let name = request.name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_GROUP_NAME
        || name.chars().any(char::is_control)
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "give the group a name of up to 60 characters",
        ));
    }
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    lock(&mut transaction, format!("people:{}", auth.user_id)).await?;
    let owned: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM share_groups WHERE owner = $1")
        .bind(me.as_slice())
        .fetch_one(&mut *transaction)
        .await
        .map_err(database_error)?;
    if owned >= MAX_OWNED_GROUPS {
        return Err(error(StatusCode::CONFLICT, "you have too many groups"));
    }
    let group_id = &crypto::random_key()[..16];
    sqlx::query("INSERT INTO share_groups (group_id, owner, name) VALUES ($1, $2, $3)")
        .bind(group_id)
        .bind(me.as_slice())
        .bind(name)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    sqlx::query(
        "INSERT INTO share_group_members (group_id, user_id, accepted) VALUES ($1, $2, TRUE)",
    )
    .bind(group_id)
    .bind(me.as_slice())
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    invite(&mut transaction, &auth, group_id, &request.members).await?;
    transaction.commit().await.map_err(database_error)?;
    Ok((
        StatusCode::CREATED,
        Json(GroupCreated {
            group_id: hex(group_id),
        }),
    ))
}

#[derive(Debug, Deserialize)]
pub struct Invitation {
    members: Vec<String>,
}

/// `POST /v1/groups/{group_id}/members`: the owner invites more people.
pub async fn invite_more(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Json(request): Json<Invitation>,
) -> ApiResult<StatusCode> {
    let group_id = group(&group_id)?;
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    sqlx::query("SELECT 1 FROM share_groups WHERE group_id = $1 AND owner = $2 FOR UPDATE")
        .bind(group_id.as_slice())
        .bind(me(&auth)?.as_slice())
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database_error)?
        .ok_or_else(no_group)?;
    invite(&mut transaction, &auth, &group_id, &request.members).await?;
    transaction.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/groups/{group_id}/accept`: take up an invitation.
pub async fn join_group(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(group_id): Path<String>,
) -> ApiResult<StatusCode> {
    let (group, me) = (group(&group_id)?, me(&auth)?);
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    let joined = sqlx::query(
        "UPDATE share_group_members SET accepted = TRUE
         WHERE group_id = $1 AND user_id = $2 AND NOT accepted",
    )
    .bind(group.as_slice())
    .bind(me.as_slice())
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    if joined.rows_affected() > 0 {
        // Their view of the chat begins here, also for someone who comes back.
        sqlx::query(
            "INSERT INTO chat_reads AS r (user_id, group_id, from_id, last_id)
             SELECT $2, $1, newest, newest
             FROM (SELECT COALESCE(MAX(id), 0) AS newest FROM chat_messages) m
             ON CONFLICT (user_id, group_id) WHERE group_id IS NOT NULL
             DO UPDATE SET from_id = EXCLUDED.from_id, last_id = EXCLUDED.last_id",
        )
        .bind(group.as_slice())
        .bind(me.as_slice())
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        transaction.commit().await.map_err(database_error)?;
        return Ok(StatusCode::NO_CONTENT);
    }
    drop(transaction);
    let already: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM share_group_members WHERE group_id = $1 AND user_id = $2)",
    )
    .bind(group.as_slice())
    .bind(me.as_slice())
    .fetch_one(&state.pool)
    .await
    .map_err(database_error)?;
    if !already {
        return Err(no_group());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /v1/groups/{group_id}/members/{user_id}`: leave, decline an invitation, or,
/// for the owner, take someone out.
pub async fn remove_member(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path((group_id, user_id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    // The owner cannot leave; the group ends instead.
    let removed = sqlx::query(
        "DELETE FROM share_group_members m USING share_groups g
         WHERE m.group_id = $1 AND g.group_id = m.group_id AND m.user_id = $2
           AND m.user_id <> g.owner AND (m.user_id = $3 OR g.owner = $3)",
    )
    .bind(group(&group_id)?.as_slice())
    .bind(user(&user_id)?.as_slice())
    .bind(me(&auth)?.as_slice())
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    if removed.rows_affected() == 0 {
        return Err(error(
            StatusCode::NOT_FOUND,
            "that person is not in the group",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /v1/groups/{group_id}`: the owner ends the group.
pub async fn delete_group(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(group_id): Path<String>,
) -> ApiResult<StatusCode> {
    let ended = sqlx::query("DELETE FROM share_groups WHERE group_id = $1 AND owner = $2")
        .bind(group(&group_id)?.as_slice())
        .bind(me(&auth)?.as_slice())
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    if ended.rows_affected() == 0 {
        return Err(no_group());
    }
    Ok(StatusCode::NO_CONTENT)
}
