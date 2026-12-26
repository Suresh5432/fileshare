//! Accounts, devices and device authentication.
//!
//! An account is a device chain (ADR 0005). The server verifies every chain it
//! stores with the same code clients use, accepts updates only as extensions of
//! what it holds, and keeps a projection of active devices for authentication.
//!
//! Login is challenge-response: the device asks for a nonce, signs it with its
//! device key, and receives a 15-minute bearer token. Only a hash of the token is
//! stored. A password only helps a new browser become a device (`logins`).

use axum::{
    Json,
    extract::{FromRequestParts, Path, State},
    http::{StatusCode, request::Parts},
};
use crypto::chain::{DeviceSet, verify_chain, verify_extension};
use crypto::keys::{SIGNATURE_LEN, SignContext, verify};
pub use crypto::keys::{account_deletion_message, auth_message};
use proto::ChainEntry;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Row, Transaction};

use crate::logins::{self, NewLogin};
use crate::{ApiError, AppState};

pub const TOKEN_LIFETIME_SECONDS: i64 = 15 * 60;
const CHALLENGE_LIFETIME_SECONDS: i64 = 120;
const MAX_CHAIN_ENTRIES: usize = 1000;

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

pub(crate) fn error(status: StatusCode, message: &'static str) -> (StatusCode, Json<ApiError>) {
    (status, Json(ApiError { error: message }))
}

pub(crate) fn database_error<E>(_: E) -> (StatusCode, Json<ApiError>) {
    error(StatusCode::SERVICE_UNAVAILABLE, "database unavailable")
}

pub(crate) fn storage_error(failure: anyhow::Error) -> (StatusCode, Json<ApiError>) {
    tracing::warn!(error = %format!("{failure:#}"), "chunk storage failed");
    error(StatusCode::SERVICE_UNAVAILABLE, "storage unavailable")
}

#[derive(Debug, Clone, Copy)]
struct AccountLimits {
    max_active_devices: usize,
    max_sessions_per_device: usize,
}

/// The caps of the account's current plan, falling back to the free plan row.
async fn account_limits(pool: &PgPool, user_id: &str) -> ApiResult<AccountLimits> {
    let row: Option<(i32, i32)> = sqlx::query_as(
        r#"SELECT COALESCE(
                  (SELECT l.max_active_devices
                   FROM billing_entitlements e
                   JOIN billing_plans p ON p.id = e.plan_id AND p.active = TRUE
                   JOIN account_limits l ON l.plan_id = p.id
                   WHERE e.user_id = $1
                     AND (e.valid_until IS NULL OR e.valid_until > now())),
                  (SELECT max_active_devices FROM account_limits WHERE plan_id = 'free')),
               COALESCE(
                  (SELECT l.max_sessions_per_device
                   FROM billing_entitlements e
                   JOIN billing_plans p ON p.id = e.plan_id AND p.active = TRUE
                   JOIN account_limits l ON l.plan_id = p.id
                   WHERE e.user_id = $1
                     AND (e.valid_until IS NULL OR e.valid_until > now())),
                  (SELECT max_sessions_per_device FROM account_limits WHERE plan_id = 'free'))"#,
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?;
    let (devices, sessions) =
        row.ok_or_else(|| error(StatusCode::SERVICE_UNAVAILABLE, "database unavailable"))?;
    let invalid = || error(StatusCode::INTERNAL_SERVER_ERROR, "invalid plan limits");
    Ok(AccountLimits {
        max_active_devices: usize::try_from(devices).map_err(|_| invalid())?,
        max_sessions_per_device: usize::try_from(sessions).map_err(|_| invalid())?,
    })
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

pub fn unhex_array<const N: usize>(text: &str) -> Option<[u8; N]> {
    unhex(text)?.try_into().ok()
}

/// A request made by an authenticated device. Use as a handler argument.
#[derive(Debug, Clone)]
pub struct AuthDevice {
    /// 32 lowercase hex characters.
    pub device_id: String,
    /// 64 lowercase hex characters; the account's user id.
    pub user_id: String,
}

impl FromRequestParts<AppState> for AuthDevice {
    type Rejection = (StatusCode, Json<ApiError>);

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        let token = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .and_then(unhex)
            .filter(|token| token.len() == 32)
            .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "missing or malformed token"))?;
        let token_hash = blake3::hash(&token);
        let row = sqlx::query(
            r#"SELECT d.device_id, d.user_id
               FROM auth_tokens t
               JOIN devices d ON d.device_id = t.device_id
               WHERE t.token_hash = $1
                 AND t.expires_at > now()
                 AND d.revoked_at IS NULL"#,
        )
        .bind(token_hash.as_bytes().as_slice())
        .fetch_optional(&state.pool)
        .await
        .map_err(database_error)?
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid or expired token"))?;
        Ok(Self {
            device_id: hex(&row.get::<Vec<u8>, _>("device_id")),
            user_id: hex(&row.get::<Vec<u8>, _>("user_id")),
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ChainBody {
    /// Each entry is a postcard-encoded `proto::ChainEntry`, hex encoded.
    pub chain: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct AccountRecord {
    pub user_id: String,
    pub active_devices: usize,
}

fn decode_chain(body: &ChainBody) -> ApiResult<Vec<ChainEntry>> {
    if body.chain.is_empty() || body.chain.len() > MAX_CHAIN_ENTRIES {
        return Err(error(StatusCode::BAD_REQUEST, "invalid chain length"));
    }
    body.chain
        .iter()
        .map(|entry| {
            unhex(entry)
                .and_then(|bytes| proto::decode::<ChainEntry>(&bytes).ok())
                .ok_or_else(|| error(StatusCode::BAD_REQUEST, "malformed chain entry"))
        })
        .collect()
}

fn encode_chain(chain: &[ChainEntry]) -> ApiResult<ChainBody> {
    Ok(ChainBody {
        chain: chain
            .iter()
            .map(|entry| proto::encode(entry).map(|bytes| hex(&bytes)))
            .collect::<Result<_, _>>()
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "encoding failed"))?,
    })
}

async fn load_chain(pool: &PgPool, user_id: &[u8]) -> ApiResult<Vec<ChainEntry>> {
    let rows =
        sqlx::query("SELECT entry FROM account_chain_entries WHERE user_id = $1 ORDER BY seq")
            .bind(user_id)
            .fetch_all(pool)
            .await
            .map_err(database_error)?;
    rows.iter()
        .map(|row| {
            proto::decode(&row.get::<Vec<u8>, _>("entry"))
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "stored chain is corrupt"))
        })
        .collect()
}

/// Write entries `from..` of a verified chain and bring the device projection in
/// line with `set`.
async fn store_chain(
    transaction: &mut Transaction<'_, Postgres>,
    chain: &[ChainEntry],
    from: usize,
    set: &DeviceSet,
) -> ApiResult<()> {
    let user_id = set.user_id.as_slice();
    for entry in &chain[from..] {
        let bytes = proto::encode(entry)
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "encoding failed"))?;
        sqlx::query("INSERT INTO account_chain_entries (user_id, seq, entry) VALUES ($1, $2, $3)")
            .bind(user_id)
            .bind(i64::try_from(entry.seq).unwrap_or(i64::MAX))
            .bind(bytes)
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?;
    }
    for device in set.active.values() {
        sqlx::query(
            r#"INSERT INTO devices (device_id, user_id, signing_public, encryption_public, name)
               VALUES ($1, $2, $3, $4, $5)
               ON CONFLICT (device_id) DO NOTHING"#,
        )
        .bind(device.device_id.as_slice())
        .bind(user_id)
        .bind(device.signing_public.as_slice())
        .bind(device.encryption_public.as_slice())
        .bind(&device.name)
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
    }
    for device_id in set.revoked.keys() {
        sqlx::query(
            "UPDATE devices SET revoked_at = COALESCE(revoked_at, now()) WHERE device_id = $1",
        )
        .bind(device_id.as_slice())
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
        sqlx::query("DELETE FROM auth_tokens WHERE device_id = $1")
            .bind(device_id.as_slice())
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?;
        // A removed device (say, a lost phone) gets no more wake-ups, and its
        // token is not kept.
        sqlx::query("DELETE FROM push_registrations WHERE device_id = $1")
            .bind(device_id.as_slice())
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?;
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct NewAccount {
    #[serde(flatten)]
    pub chain: ChainBody,
    /// A username and password from the start. The account must have one device, whose
    /// key they seal.
    pub login: Option<NewLogin>,
}

/// `POST /v1/accounts` with a chain starting at its genesis entry.
pub async fn create_account(
    State(state): State<AppState>,
    Json(body): Json<NewAccount>,
) -> ApiResult<(StatusCode, Json<AccountRecord>)> {
    let chain = decode_chain(&body.chain)?;
    let set = verify_chain(&chain).map_err(|_| error(StatusCode::BAD_REQUEST, "invalid chain"))?;
    let limits = account_limits(&state.pool, &hex(&set.user_id)).await?;
    if set.active.len() > limits.max_active_devices {
        return Err(error(
            StatusCode::PAYMENT_REQUIRED,
            "device limit reached for this plan",
        ));
    }
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    let inserted = sqlx::query("INSERT INTO accounts (user_id) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(set.user_id.as_slice())
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
    if inserted.rows_affected() == 0 {
        return Err(error(StatusCode::CONFLICT, "account already exists"));
    }
    // A device belongs to exactly one account.
    for device_id in set.active.keys().chain(set.revoked.keys()) {
        let taken = sqlx::query("SELECT 1 FROM devices WHERE device_id = $1")
            .bind(device_id.as_slice())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(database_error)?;
        if taken.is_some() {
            return Err(error(
                StatusCode::CONFLICT,
                "device belongs to another account",
            ));
        }
    }
    store_chain(&mut transaction, &chain, 0, &set).await?;
    if let Some(login) = &body.login {
        let mut devices = set.active.keys();
        let (Some(device), None) = (devices.next(), devices.next()) else {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "an account with a login starts with one device",
            ));
        };
        logins::store(&state, &mut transaction, &set.user_id, device, login).await?;
    }
    transaction.commit().await.map_err(database_error)?;
    Ok((
        StatusCode::CREATED,
        Json(AccountRecord {
            user_id: hex(&set.user_id),
            active_devices: set.active.len(),
        }),
    ))
}

/// `GET /v1/accounts/{user_id}/chain`. Public: contacts need it to encrypt to an
/// account's devices, and they verify it themselves.
pub async fn get_chain(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
) -> ApiResult<Json<ChainBody>> {
    let user_id: [u8; 32] =
        unhex_array(&user_id).ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid user id"))?;
    let chain = load_chain(&state.pool, &user_id).await?;
    if chain.is_empty() {
        return Err(error(StatusCode::NOT_FOUND, "account not found"));
    }
    Ok(Json(encode_chain(&chain)?))
}

/// `PUT /v1/accounts/{user_id}/chain` with the full, extended chain. The new
/// entries are authorized by their signatures, so no token is needed.
pub async fn update_chain(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
    Json(body): Json<ChainBody>,
) -> ApiResult<Json<AccountRecord>> {
    let user_id: [u8; 32] =
        unhex_array(&user_id).ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid user id"))?;
    let chain = decode_chain(&body)?;
    let limits = account_limits(&state.pool, &hex(&user_id)).await?;
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    // Serialize concurrent updates to one account.
    let exists = sqlx::query("SELECT 1 FROM accounts WHERE user_id = $1 FOR UPDATE")
        .bind(user_id.as_slice())
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database_error)?;
    if exists.is_none() {
        return Err(error(StatusCode::NOT_FOUND, "account not found"));
    }
    let stored = load_chain(&state.pool, &user_id).await?;
    let set = verify_extension(&stored, &chain).map_err(|_| {
        error(
            StatusCode::CONFLICT,
            "chain does not extend the stored chain",
        )
    })?;
    if set.active.len() > limits.max_active_devices {
        return Err(error(
            StatusCode::PAYMENT_REQUIRED,
            "device limit reached for this plan",
        ));
    }
    for device_id in set.active.keys() {
        let owner = sqlx::query("SELECT user_id FROM devices WHERE device_id = $1")
            .bind(device_id.as_slice())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(database_error)?;
        if let Some(row) = owner
            && row.get::<Vec<u8>, _>("user_id") != user_id.as_slice()
        {
            return Err(error(
                StatusCode::CONFLICT,
                "device belongs to another account",
            ));
        }
    }
    store_chain(&mut transaction, &chain, stored.len(), &set).await?;
    transaction.commit().await.map_err(database_error)?;
    Ok(Json(AccountRecord {
        user_id: hex(&set.user_id),
        active_devices: set.active.len(),
    }))
}

#[derive(Debug, Deserialize)]
pub struct ChallengeRequest {
    pub device_id: String,
}

#[derive(Debug, Serialize)]
pub struct ChallengeRecord {
    pub nonce: String,
    pub expires_in: i64,
}

/// `POST /v1/auth/challenge`.
pub async fn create_challenge(
    State(state): State<AppState>,
    Json(request): Json<ChallengeRequest>,
) -> ApiResult<Json<ChallengeRecord>> {
    let device_id: [u8; 16] = unhex_array(&request.device_id)
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "invalid device id"))?;
    let nonce = crypto::random_key();
    sqlx::query("DELETE FROM auth_challenges WHERE expires_at <= now()")
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    sqlx::query(
        r#"INSERT INTO auth_challenges (nonce, device_id, expires_at)
           VALUES ($1, $2, now() + make_interval(secs => $3))"#,
    )
    .bind(nonce.as_slice())
    .bind(device_id.as_slice())
    .bind(CHALLENGE_LIFETIME_SECONDS as f64)
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    Ok(Json(ChallengeRecord {
        nonce: hex(&nonce),
        expires_in: CHALLENGE_LIFETIME_SECONDS,
    }))
}

#[derive(Debug, Deserialize)]
pub struct TokenRequest {
    pub device_id: String,
    pub nonce: String,
    pub signature: String,
}

#[derive(Debug, Serialize)]
pub struct TokenRecord {
    pub token: String,
    pub expires_in: i64,
    pub user_id: String,
}

/// `POST /v1/auth/token`: exchange a signed challenge for a bearer token.
pub async fn issue_token(
    State(state): State<AppState>,
    Json(request): Json<TokenRequest>,
) -> ApiResult<Json<TokenRecord>> {
    let unauthorized = || error(StatusCode::UNAUTHORIZED, "authentication failed");
    let device_id: [u8; 16] = unhex_array(&request.device_id).ok_or_else(unauthorized)?;
    let nonce: [u8; 32] = unhex_array(&request.nonce).ok_or_else(unauthorized)?;
    let signature: [u8; SIGNATURE_LEN] =
        unhex_array(&request.signature).ok_or_else(unauthorized)?;

    // Consume the challenge whether or not the signature turns out valid.
    let challenge = sqlx::query(
        r#"DELETE FROM auth_challenges
           WHERE nonce = $1 AND device_id = $2 AND expires_at > now()
           RETURNING nonce"#,
    )
    .bind(nonce.as_slice())
    .bind(device_id.as_slice())
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?;
    if challenge.is_none() {
        return Err(unauthorized());
    }
    let device = sqlx::query(
        "SELECT user_id, signing_public FROM devices WHERE device_id = $1 AND revoked_at IS NULL",
    )
    .bind(device_id.as_slice())
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?
    .ok_or_else(unauthorized)?;
    let signing_public: [u8; 32] = device
        .get::<Vec<u8>, _>("signing_public")
        .try_into()
        .map_err(|_| unauthorized())?;
    verify(
        &signing_public,
        SignContext::AuthChallenge,
        &auth_message(&nonce, &device_id),
        &signature,
    )
    .map_err(|_| unauthorized())?;
    let user_id = hex(&device.get::<Vec<u8>, _>("user_id"));
    let limits = account_limits(&state.pool, &user_id).await?;

    let token = crypto::random_key();
    sqlx::query("DELETE FROM auth_tokens WHERE expires_at <= now()")
        .execute(&state.pool)
        .await
        .map_err(database_error)?;
    // Prune before inserting so the new token always survives, even when the
    // existing tokens have the same expiry.
    sqlx::query(
        r#"DELETE FROM auth_tokens
           WHERE device_id = $1
             AND expires_at > now()
             AND token_hash IN (
                 SELECT token_hash FROM auth_tokens
                 WHERE device_id = $1 AND expires_at > now()
                 ORDER BY expires_at DESC, token_hash DESC
                 OFFSET $2
             )"#,
    )
    .bind(device_id.as_slice())
    .bind(i64::try_from(limits.max_sessions_per_device.saturating_sub(1)).unwrap_or(i64::MAX))
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    sqlx::query(
        r#"INSERT INTO auth_tokens (token_hash, device_id, expires_at)
           VALUES ($1, $2, now() + make_interval(secs => $3))"#,
    )
    .bind(blake3::hash(&token).as_bytes().as_slice())
    .bind(device_id.as_slice())
    .bind(TOKEN_LIFETIME_SECONDS as f64)
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    Ok(Json(TokenRecord {
        token: hex(&token),
        expires_in: TOKEN_LIFETIME_SECONDS,
        user_id,
    }))
}

#[derive(Debug, Deserialize)]
pub struct DeletionRequest {
    /// A challenge from `POST /v1/auth/challenge` for this device.
    pub nonce: String,
    /// The device's signature over `account_deletion_message`.
    pub signature: String,
}

/// `POST /v1/accounts/{user_id}/delete`: delete the account and everything the server
/// holds for it. Needs a token from one of its active devices and that device's
/// signature over a fresh challenge, so a leaked token alone cannot do it.
///
/// Removed: the device chain and devices, sign-in tokens and challenges, shares
/// and share links the account sent, its copies of shares sent to it, clipboard
/// items, synced documents, push registrations and queued notifications,
/// presence and signals, and its plan and subscription records. Subscriptions
/// bought through an app store must still be cancelled in that store.
pub async fn delete_account(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(user_id): Path<String>,
    Json(request): Json<DeletionRequest>,
) -> ApiResult<StatusCode> {
    if user_id != auth.user_id {
        return Err(error(
            StatusCode::FORBIDDEN,
            "a device can delete only its own account",
        ));
    }
    let refused = || error(StatusCode::UNAUTHORIZED, "deletion was not confirmed");
    let user: [u8; 32] = unhex_array(&user_id).ok_or_else(refused)?;
    let device_id: [u8; 16] = unhex_array(&auth.device_id).ok_or_else(refused)?;
    let nonce: [u8; 32] = unhex_array(&request.nonce).ok_or_else(refused)?;
    let signature: [u8; SIGNATURE_LEN] = unhex_array(&request.signature).ok_or_else(refused)?;

    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    // Consume the challenge whether or not the signature turns out valid.
    let challenge = sqlx::query(
        r#"DELETE FROM auth_challenges
           WHERE nonce = $1 AND device_id = $2 AND expires_at > now()
           RETURNING nonce"#,
    )
    .bind(nonce.as_slice())
    .bind(device_id.as_slice())
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?;
    let signing_public: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT signing_public FROM devices
         WHERE device_id = $1 AND user_id = $2 AND revoked_at IS NULL",
    )
    .bind(device_id.as_slice())
    .bind(user.as_slice())
    .fetch_optional(&mut *transaction)
    .await
    .map_err(database_error)?;
    let confirmed = challenge.is_some()
        && signing_public
            .and_then(|key| <[u8; 32]>::try_from(key).ok())
            .is_some_and(|key| {
                verify(
                    &key,
                    SignContext::AccountDeletion,
                    &account_deletion_message(&user, &nonce),
                    &signature,
                )
                .is_ok()
            });
    if !confirmed {
        // Keep the challenge consumed.
        transaction.commit().await.map_err(database_error)?;
        return Err(refused());
    }
    // A card subscription would go on charging once the account is gone. Store
    // subscriptions can only be cancelled by the user, in the store.
    if let Some(stripe) = &state.payments.stripe
        && let Err(problem) = stripe.cancel_for_account(&state.pool, &user_id).await
    {
        transaction.commit().await.map_err(database_error)?;
        tracing::warn!(%problem, "could not cancel card subscriptions of an account being deleted");
        return Err(error(
            StatusCode::BAD_GATEWAY,
            "could not cancel the card subscription; try again",
        ));
    }

    erase_account(&mut transaction, &user)
        .await
        .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    tracing::info!("an account was deleted at its owner's request");
    Ok(StatusCode::NO_CONTENT)
}

/// Delete everything the server holds for an account, inside `transaction`.
/// Returns whether the account existed. Used by the signed deletion above and by
/// the operator's `delete-account` command for verified web requests.
pub async fn erase_account(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user: &[u8; 32],
) -> Result<bool, sqlx::Error> {
    let user_id = hex(user);
    let devices: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT device_id FROM devices WHERE user_id = $1")
            .bind(user.as_slice())
            .fetch_all(&mut **transaction)
            .await?;
    let device_hex: Vec<String> = devices.iter().map(|id| hex(id)).collect();
    let statements: [(&str, Binding); 12] = [
        // Shares others sent only to this account's devices: nobody can fetch them now.
        (
            "DELETE FROM mailbox_shares s
             WHERE EXISTS (SELECT 1 FROM mailbox_recipients r
                           WHERE r.share_id = s.share_id AND r.device_id = ANY($1))
               AND NOT EXISTS (SELECT 1 FROM mailbox_recipients r
                               WHERE r.share_id = s.share_id AND NOT (r.device_id = ANY($1)))",
            Binding::Devices,
        ),
        // Chunks and recipient rows cascade from their share.
        (
            "DELETE FROM mailbox_shares WHERE owner_id = $1",
            Binding::UserHex,
        ),
        (
            "DELETE FROM link_shares WHERE owner_id = $1",
            Binding::UserHex,
        ),
        (
            "DELETE FROM mailbox_recipients WHERE device_id = ANY($1)",
            Binding::Devices,
        ),
        (
            "DELETE FROM push_notifications WHERE device_id = ANY($1)",
            Binding::Devices,
        ),
        (
            "DELETE FROM auth_challenges WHERE device_id = ANY($1)",
            Binding::Devices,
        ),
        (
            "DELETE FROM relay_presence WHERE device_id = ANY($1)",
            Binding::DevicesHex,
        ),
        (
            "DELETE FROM relay_signals WHERE recipient_device_id = ANY($1) OR sender_device_id = ANY($1)",
            Binding::DevicesHex,
        ),
        (
            "DELETE FROM billing_entitlements WHERE user_id = $1",
            Binding::UserHex,
        ),
        (
            "DELETE FROM billing_subscriptions WHERE user_id = $1",
            Binding::UserHex,
        ),
        (
            "DELETE FROM billing_customers WHERE user_id = $1",
            Binding::UserHex,
        ),
        // Chain entries, devices, tokens, push registrations, clipboard items, the
        // login and synced documents cascade from the account.
        ("DELETE FROM accounts WHERE user_id = $1", Binding::User),
    ];
    let mut last = 0;
    for (statement, binding) in statements {
        let query = sqlx::query(statement);
        let query = match binding {
            Binding::User => query.bind(user.as_slice()),
            Binding::UserHex => query.bind(user_id.as_str()),
            Binding::Devices => query.bind(&devices),
            Binding::DevicesHex => query.bind(&device_hex),
        };
        last = query.execute(&mut **transaction).await?.rows_affected();
    }
    // The last statement deletes the account row itself.
    Ok(last > 0)
}

enum Binding {
    User,
    UserHex,
    Devices,
    DevicesHex,
}
