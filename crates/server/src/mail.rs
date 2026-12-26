//! Codes sent by email, to confirm an address and to set a forgotten password (ADR 0013).
//!
//! Any SMTP service will do. `SHARELY_SMTP_URL` names it with its account,
//! `SHARELY_MAIL_FROM` is the sender, and `SHARELY_RECOVERY_KEY` seals what a code gives
//! back. Without all three no codes are sent, and a forgotten password cannot be reset.

use axum::{Json, http::StatusCode};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor, message::Mailbox};
use sqlx::{PgConnection, PgPool};
use std::sync::Arc;

use crate::ApiError;
use crate::accounts::{database_error, error};
use crate::ratelimit::Client;

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

const LIFETIME_MINUTES: i32 = 10;
/// Wrong codes before a new one is needed.
const ATTEMPTS: i32 = 5;
/// Codes to one address, or asked for by one client: this many at once, then one in
/// every so many seconds.
const PER_CONTACT: (f64, f64) = (5.0, 1800.0);
const PER_CLIENT: (f64, f64) = (10.0, 600.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Confirm,
    Reset,
}

impl Purpose {
    fn name(self) -> &'static str {
        match self {
            Purpose::Confirm => "confirm",
            Purpose::Reset => "reset",
        }
    }
}

#[derive(Clone)]
pub struct Mail {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    pub(crate) recovery_key: Arc<[u8; 32]>,
}

/// Whether a code can be sent there.
pub(crate) fn reaches(contact: &str) -> bool {
    contact.contains('@')
}

impl Mail {
    /// `url` is `smtps://user:password@host` or `smtp://user:password@host:587?tls=required`.
    pub fn new(url: &str, from: &str, recovery_key: [u8; 32]) -> Result<Self, String> {
        Ok(Self {
            // The address may hold a password, so it is not repeated.
            transport: AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
                .map_err(|_| "SHARELY_SMTP_URL is not an SMTP address".to_owned())?
                .build(),
            from: from
                .parse()
                .map_err(|_| "SHARELY_MAIL_FROM is not an email address".to_owned())?,
            recovery_key: Arc::new(recovery_key),
        })
    }

    fn code_hash(&self, purpose: Purpose, contact: &str, code: &str) -> [u8; 32] {
        let key = blake3::derive_key("sharely 2026 emailed code v1", &*self.recovery_key);
        let text = format!("{}:{contact}:{code}", purpose.name());
        *blake3::keyed_hash(&key, text.as_bytes()).as_bytes()
    }

    /// Send a new code, in place of an earlier one. Returns before it is sent, so how long
    /// this takes tells nothing.
    pub(crate) async fn send_code(
        &self,
        pool: &PgPool,
        purpose: Purpose,
        contact: &str,
    ) -> ApiResult<()> {
        let random = u64::from_le_bytes(crypto::random_key()[..8].try_into().expect("8 bytes"));
        let code = format!("{:06}", random % 1_000_000);
        sqlx::query(
            "INSERT INTO login_codes (contact, purpose, code_hash, expires_at)
             VALUES ($1, $2, $3, now() + make_interval(mins => $4))
             ON CONFLICT (contact, purpose) DO UPDATE SET
                 code_hash = EXCLUDED.code_hash, attempts = 0, expires_at = EXCLUDED.expires_at",
        )
        .bind(contact)
        .bind(purpose.name())
        .bind(self.code_hash(purpose, contact, &code).as_slice())
        .bind(LIFETIME_MINUTES)
        .execute(pool)
        .await
        .map_err(database_error)?;
        let to = contact
            .parse()
            .map_err(|_| error(StatusCode::BAD_REQUEST, "that email address cannot be used"))?;
        let what = match purpose {
            Purpose::Confirm => "confirm your email address",
            Purpose::Reset => "set a new password",
        };
        let message = Message::builder()
            .from(self.from.clone())
            .to(Mailbox::new(None, to))
            .subject(format!("{code} is your Sharely code"))
            .body(format!(
                "Enter this code in Sharely to {what}:\n\n{code}\n\n\
                 It works for {LIFETIME_MINUTES} minutes. Give it to nobody. If you did not \
                 ask for it, ignore this email.\n"
            ))
            .map_err(|_| error(StatusCode::BAD_REQUEST, "that email address cannot be used"))?;
        let transport = self.transport.clone();
        tokio::spawn(async move {
            if let Err(error) = transport.send(message).await {
                tracing::error!(%error, "a sign-in code could not be sent");
            }
        });
        Ok(())
    }

    /// Check a code. It counts as an attempt even if the caller then fails; `use_code`
    /// ends its use.
    pub(crate) async fn check_code(
        &self,
        pool: &PgPool,
        purpose: Purpose,
        contact: &str,
        code: &str,
    ) -> ApiResult<()> {
        let stored: Option<Vec<u8>> = sqlx::query_scalar(
            "UPDATE login_codes SET attempts = attempts + 1
             WHERE contact = $1 AND purpose = $2 AND expires_at > now() AND attempts < $3
             RETURNING code_hash",
        )
        .bind(contact)
        .bind(purpose.name())
        .bind(ATTEMPTS)
        .fetch_optional(pool)
        .await
        .map_err(database_error)?;
        // Hashes under a key only the server has, so comparing them tells nothing.
        if stored.as_deref() == Some(self.code_hash(purpose, contact, code).as_slice()) {
            Ok(())
        } else {
            Err(wrong_code())
        }
    }
}

pub(crate) fn wrong_code() -> (StatusCode, Json<ApiError>) {
    error(
        StatusCode::FORBIDDEN,
        "that code is wrong or has expired; ask for a new one if it keeps failing",
    )
}

/// The code was used.
pub(crate) async fn use_code(
    connection: &mut PgConnection,
    purpose: Purpose,
    contact: &str,
) -> ApiResult<()> {
    let used = sqlx::query("DELETE FROM login_codes WHERE contact = $1 AND purpose = $2")
        .bind(contact)
        .bind(purpose.name())
        .execute(connection)
        .await
        .map_err(database_error)?;
    // Another request used it meanwhile.
    if used.rows_affected() == 0 {
        return Err(wrong_code());
    }
    Ok(())
}

/// Refuse to send too many codes to one person, or for one client.
pub(crate) async fn limit_codes(
    pool: &PgPool,
    whom: &str,
    client: Option<Client>,
) -> ApiResult<()> {
    let mut buckets = vec![(format!("code:{whom}"), PER_CONTACT)];
    if let Some(Client(address)) = client {
        buckets.push((format!("code-client:{address}"), PER_CLIENT));
    }
    for (bucket, (burst, seconds)) in buckets {
        let granted: f64 = sqlx::query_scalar("SELECT granted FROM rate_limit_take($1, 1, $2, $3)")
            .bind(bucket)
            .bind(burst)
            .bind(seconds)
            .fetch_one(pool)
            .await
            .map_err(database_error)?;
        if granted < 1.0 {
            return Err(error(
                StatusCode::TOO_MANY_REQUESTS,
                "too many codes were asked for; try again in half an hour",
            ));
        }
    }
    Ok(())
}
