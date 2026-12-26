//! Usernames and passwords (ADR 0013).
//!
//! A password only opens a sealed box that this server stores and cannot read. The box
//! holds the key of one of the account's devices, with which a new browser adds itself
//! to the device chain. Everything after that is device authentication as usual.

use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Row, Transaction};

use crate::accounts::{AuthDevice, database_error, error, hex, unhex, unhex_array};
use crate::{ApiError, AppState};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

/// Attempts on one account: this many at once, then one a minute. Counted whether or
/// not the account exists, on top of the limit for each client address.
const ATTEMPTS: f64 = 20.0;
const ATTEMPT_SECONDS: f64 = 60.0;

/// A sealed box is a nonce, a tag and at most a seed and an account id.
const MAX_BOX: usize = 256;

/// A password or recovery code as the server sees it, both fields in hex.
#[derive(Debug, Deserialize)]
pub struct Lock {
    pub proof: String,
    /// The vault key, sealed under the secret.
    pub sealed: String,
}

impl Lock {
    fn read(&self) -> ApiResult<(Vec<u8>, Vec<u8>)> {
        Ok((proof_hash(&self.proof)?, sealed_box(&self.sealed)?))
    }
}

fn malformed() -> (StatusCode, Json<ApiError>) {
    error(StatusCode::BAD_REQUEST, "malformed sign-in details")
}

fn proof_hash(proof: &str) -> ApiResult<Vec<u8>> {
    let proof: [u8; 32] = unhex_array(proof).ok_or_else(malformed)?;
    Ok(blake3::hash(&proof).as_bytes().to_vec())
}

fn sealed_box(text: &str) -> ApiResult<Vec<u8>> {
    unhex(text)
        .filter(|bytes| !bytes.is_empty() && bytes.len() <= MAX_BOX)
        .ok_or_else(malformed)
}

fn vault_id(text: &str) -> ApiResult<[u8; 16]> {
    unhex_array(text).ok_or_else(malformed)
}

/// 3 to 30 of `a-z 0-9 . _ -`, starting with a letter or digit, and with a letter in it
/// so that it is never taken for a phone number. Clients lower the case.
fn is_username(name: &str) -> bool {
    (3..=30).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().any(|b| b.is_ascii_lowercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// An email address in lower case, or `+`, a country code and a number, digits only.
fn is_contact(contact: &str) -> bool {
    if let Some(digits) = contact.strip_prefix('+') {
        return (8..=15).contains(&digits.len())
            && !digits.starts_with('0')
            && digits.bytes().all(|b| b.is_ascii_digit());
    }
    let Some((name, host)) = contact.split_once('@') else {
        return false;
    };
    let plain = |part: &str| {
        !part.is_empty()
            && !part
                .chars()
                .any(|c| c == '@' || c.is_whitespace() || c.is_control() || c.is_uppercase())
    };
    contact.len() <= 254
        && plain(name)
        && plain(host)
        && host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
}

fn check_contact(contact: &str) -> ApiResult<()> {
    if is_contact(contact) {
        Ok(())
    } else {
        Err(error(
            StatusCode::BAD_REQUEST,
            "that is not an email address or a phone number with its country code",
        ))
    }
}

/// Which name of a login is taken.
fn taken(failure: sqlx::Error) -> (StatusCode, Json<ApiError>) {
    match failure.as_database_error() {
        Some(problem) if problem.is_unique_violation() => error(
            StatusCode::CONFLICT,
            if problem.constraint() == Some("logins_contact_key") {
                "that email address or phone number already has an account"
            } else {
                "that username is taken"
            },
        ),
        _ => database_error(failure),
    }
}

#[derive(Debug, Deserialize)]
pub struct NewLogin {
    pub username: String,
    pub contact: String,
    /// 16 random bytes, in hex.
    pub salt: String,
    pub vault_id: String,
    pub password: Lock,
    pub recovery: Lock,
    /// The seed of the device that sends this, sealed under the vault key.
    pub sealed_key: String,
}

/// Give the account this login, in place of any it has.
pub(crate) async fn store(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: &[u8],
    device_id: &[u8],
    login: &NewLogin,
) -> ApiResult<()> {
    if !is_username(&login.username) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "a username is 3 to 30 letters, digits, dots, dashes or underscores, with a letter",
        ));
    }
    check_contact(&login.contact)?;
    let (password_proof, password_lock) = login.password.read()?;
    let (recovery_proof, recovery_lock) = login.recovery.read()?;
    sqlx::query(
        r#"INSERT INTO logins (user_id, username, vault_id, password_proof, password_lock,
                               recovery_proof, recovery_lock, sealed_key, key_device,
                               contact, salt)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
           ON CONFLICT (user_id) DO UPDATE SET
               username = EXCLUDED.username, vault_id = EXCLUDED.vault_id,
               password_proof = EXCLUDED.password_proof, password_lock = EXCLUDED.password_lock,
               recovery_proof = EXCLUDED.recovery_proof, recovery_lock = EXCLUDED.recovery_lock,
               sealed_key = EXCLUDED.sealed_key, key_device = EXCLUDED.key_device,
               contact = EXCLUDED.contact, salt = EXCLUDED.salt,
               parked = FALSE, updated_at = now()"#,
    )
    .bind(user_id)
    .bind(&login.username)
    .bind(vault_id(&login.vault_id)?.as_slice())
    .bind(password_proof)
    .bind(password_lock)
    .bind(recovery_proof)
    .bind(recovery_lock)
    .bind(sealed_box(&login.sealed_key)?)
    .bind(device_id)
    .bind(&login.contact)
    .bind(
        unhex_array::<16>(&login.salt)
            .ok_or_else(malformed)?
            .as_slice(),
    )
    .execute(&mut **transaction)
    .await
    .map_err(taken)?;
    Ok(())
}

fn ids(auth: &AuthDevice) -> ApiResult<(Vec<u8>, Vec<u8>)> {
    match (unhex(&auth.user_id), unhex(&auth.device_id)) {
        (Some(user), Some(device)) => Ok((user, device)),
        _ => Err(malformed()),
    }
}

/// `PUT /v1/login`: set or replace the account's username, password and recovery code.
/// The device that asks is the one whose key is sealed.
pub async fn put(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(login): Json<NewLogin>,
) -> ApiResult<StatusCode> {
    let (user, device) = ids(&auth)?;
    let mut transaction = state.pool.begin().await.map_err(database_error)?;
    store(&mut transaction, &user, &device, &login).await?;
    transaction.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct LoginRecord {
    pub username: String,
    pub contact: String,
    pub salt: String,
    pub vault_id: String,
    pub sealed_key: String,
    pub key_device: String,
}

/// `GET /v1/login`: the account's login, or `null`.
pub async fn get(
    auth: AuthDevice,
    State(state): State<AppState>,
) -> ApiResult<Json<Option<LoginRecord>>> {
    let (user, _) = ids(&auth)?;
    let row = sqlx::query(
        "SELECT username, contact, salt, vault_id, sealed_key, key_device
         FROM logins WHERE user_id = $1",
    )
    .bind(user)
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?;
    Ok(Json(row.map(|row| LoginRecord {
        username: row.get("username"),
        contact: row.get("contact"),
        salt: hex(&row.get::<Vec<u8>, _>("salt")),
        vault_id: hex(&row.get::<Vec<u8>, _>("vault_id")),
        sealed_key: hex(&row.get::<Vec<u8>, _>("sealed_key")),
        key_device: hex(&row.get::<Vec<u8>, _>("key_device")),
    })))
}

#[derive(Debug, Deserialize)]
pub struct LoginChange {
    /// The vault the new boxes belong to; must be the one stored.
    pub vault_id: String,
    pub contact: Option<String>,
    pub password: Option<Lock>,
    pub recovery: Option<Lock>,
    /// The seed of the device that sends this, to take the place of the one stored.
    pub sealed_key: Option<String>,
}

/// `PATCH /v1/login`: change some of it, keeping the vault key.
pub async fn patch(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(change): Json<LoginChange>,
) -> ApiResult<StatusCode> {
    let (user, device) = ids(&auth)?;
    if let Some(contact) = &change.contact {
        check_contact(contact)?;
    }
    let (password_proof, password_lock) =
        change.password.map(|lock| lock.read()).transpose()?.unzip();
    let (recovery_proof, recovery_lock) =
        change.recovery.map(|lock| lock.read()).transpose()?.unzip();
    let sealed_key = change.sealed_key.as_deref().map(sealed_box).transpose()?;
    let changed = sqlx::query(
        r#"UPDATE logins SET
               password_proof = COALESCE($3, password_proof),
               password_lock = COALESCE($4, password_lock),
               recovery_proof = COALESCE($5, recovery_proof),
               recovery_lock = COALESCE($6, recovery_lock),
               key_device = CASE WHEN $7::bytea IS NULL THEN key_device ELSE $8 END,
               parked = parked AND $7::bytea IS NULL,
               sealed_key = COALESCE($7, sealed_key),
               contact = COALESCE($9, contact),
               updated_at = now()
           WHERE user_id = $1 AND vault_id = $2"#,
    )
    .bind(user)
    .bind(vault_id(&change.vault_id)?.as_slice())
    .bind(password_proof)
    .bind(password_lock)
    .bind(recovery_proof)
    .bind(recovery_lock)
    .bind(sealed_key)
    .bind(device)
    .bind(change.contact)
    .execute(&state.pool)
    .await
    .map_err(taken)?;
    if changed.rows_affected() == 0 {
        return Err(error(
            StatusCode::CONFLICT,
            "the sign-in details were changed on another device",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
pub struct Claimed {
    pub claimed: bool,
}

/// `POST /v1/login/park`: the device whose key is sealed was signed out, so the next
/// sign-in may take it over instead of adding a device.
pub async fn park(auth: AuthDevice, State(state): State<AppState>) -> ApiResult<Json<Claimed>> {
    set_parked(&auth, &state, true).await
}

/// `POST /v1/login/claim`: take over the parked device. Only one sign-in gets it.
pub async fn claim(auth: AuthDevice, State(state): State<AppState>) -> ApiResult<Json<Claimed>> {
    set_parked(&auth, &state, false).await
}

async fn set_parked(auth: &AuthDevice, state: &AppState, parked: bool) -> ApiResult<Json<Claimed>> {
    let (user, device) = ids(auth)?;
    let changed = sqlx::query(
        "UPDATE logins SET parked = $3 WHERE user_id = $1 AND key_device = $2 AND parked <> $3",
    )
    .bind(user)
    .bind(device)
    .bind(parked)
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    Ok(Json(Claimed {
        claimed: changed.rows_affected() == 1,
    }))
}

/// Which account a typed name means: a username, an email address or a phone number.
#[derive(Debug, Deserialize)]
pub struct NameRequest {
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct Salt {
    pub salt: String,
}

fn is_name(name: &str) -> bool {
    is_username(name) || is_contact(name)
}

/// `POST /v1/auth/salt`: what to stretch the password with. A name nobody has gets a
/// made-up salt, always the same, so the answer does not tell whether it exists.
pub async fn salt(
    State(state): State<AppState>,
    Json(request): Json<NameRequest>,
) -> ApiResult<Json<Salt>> {
    if !is_name(&request.name) {
        return Err(malformed());
    }
    let stored: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT salt FROM logins WHERE username = $1 OR contact = $1")
            .bind(&request.name)
            .fetch_optional(&state.pool)
            .await
            .map_err(database_error)?;
    let salt = stored.unwrap_or_else(|| {
        let key = blake3::derive_key("sharely 2026 unknown login salt v1", &*state.url_key);
        blake3::keyed_hash(&key, request.name.as_bytes()).as_bytes()[..16].to_vec()
    });
    Ok(Json(Salt { salt: hex(&salt) }))
}

#[derive(Debug, Deserialize)]
pub struct OpenRequest {
    /// The username, email address or phone number.
    pub name: String,
    /// In hex, from the password or, with `recovery`, from the recovery code.
    pub proof: String,
    #[serde(default)]
    pub recovery: bool,
}

#[derive(Debug, Serialize)]
pub struct OpenedLogin {
    pub vault_id: String,
    /// The vault key, sealed under the secret that was proved.
    pub lock: String,
    pub sealed_key: String,
}

/// `POST /v1/auth/login`: the sealed boxes, for whoever knows the password. The answer
/// does not tell a wrong password from an unknown name.
pub async fn open(
    State(state): State<AppState>,
    Json(request): Json<OpenRequest>,
) -> ApiResult<Json<OpenedLogin>> {
    let refused = || {
        error(
            StatusCode::UNAUTHORIZED,
            if request.recovery {
                "wrong name or recovery code"
            } else {
                "wrong name or password"
            },
        )
    };
    if !is_name(&request.name) {
        return Err(refused());
    }
    let proof = proof_hash(&request.proof)?;
    // One allowance for an account, whichever of its names is tried.
    let account: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT user_id FROM logins WHERE username = $1 OR contact = $1")
            .bind(&request.name)
            .fetch_optional(&state.pool)
            .await
            .map_err(database_error)?;
    let attempts = account.as_deref().map_or_else(|| request.name.clone(), hex);
    let granted: f64 = sqlx::query_scalar("SELECT granted FROM rate_limit_take($1, 1, $2, $3)")
        .bind(format!("login:{attempts}"))
        .bind(ATTEMPTS)
        .bind(ATTEMPT_SECONDS)
        .fetch_one(&state.pool)
        .await
        .map_err(database_error)?;
    if granted < 1.0 {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many attempts for this account; try again in a few minutes",
        ));
    }
    // The proofs are 256-bit keys and stored hashed, so comparing them in the database
    // tells a guesser nothing.
    let row = sqlx::query(
        r#"SELECT l.vault_id, l.sealed_key, d.revoked_at IS NULL AS active,
                  CASE WHEN $3 THEN l.recovery_lock ELSE l.password_lock END AS lock
           FROM logins l JOIN devices d ON d.device_id = l.key_device
           WHERE l.user_id = $1
             AND $2 = CASE WHEN $3 THEN l.recovery_proof ELSE l.password_proof END"#,
    )
    .bind(account)
    .bind(proof)
    .bind(request.recovery)
    .fetch_optional(&state.pool)
    .await
    .map_err(database_error)?
    .ok_or_else(refused)?;
    if !row.get::<bool, _>("active") {
        return Err(error(
            StatusCode::CONFLICT,
            "the device behind this password was removed; open Sharely in a browser that is still signed in, then try again",
        ));
    }
    Ok(Json(OpenedLogin {
        vault_id: hex(&row.get::<Vec<u8>, _>("vault_id")),
        lock: hex(&row.get::<Vec<u8>, _>("lock")),
        sealed_key: hex(&row.get::<Vec<u8>, _>("sealed_key")),
    }))
}
