//! Codes sent by email, to confirm an address and to set a forgotten password (ADR 0013).
//!
//! Any SMTP service will do. `SHARELY_SMTP_URL` names it with its account,
//! `SHARELY_MAIL_FROM` is the sender, and `SHARELY_RECOVERY_KEY` seals what a code gives
//! back. Without all three no codes are sent, and a forgotten password cannot be reset.

use axum::{Json, http::StatusCode};
use hickory_resolver::{
    TokioResolver,
    proto::rr::{Name, RData},
};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor, message::Mailbox};
use sqlx::{PgConnection, PgPool};
use std::{sync::Arc, time::Duration};

use crate::ApiError;
use crate::accounts::{database_error, error};
use crate::ratelimit::Client;

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

/// How long the mail service and the name servers have to answer.
const SEND_TIME: Duration = Duration::from_secs(20);
const LOOKUP_TIME: Duration = Duration::from_secs(4);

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
    /// Looks up whether a domain takes email.
    resolver: Option<TokioResolver>,
    pub(crate) recovery_key: Arc<[u8; 32]>,
}

impl Mail {
    /// `url` is `smtps://user:password@host` or `smtp://user:password@host:587?tls=required`.
    pub fn new(url: &str, from: &str, recovery_key: [u8; 32]) -> Result<Self, String> {
        Ok(Self {
            // The address may hold a password, so it is not repeated.
            transport: AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
                .map_err(|_| "SHARELY_SMTP_URL is not an SMTP address".to_owned())?
                .timeout(Some(SEND_TIME))
                .build(),
            resolver: None,
            from: from
                .parse()
                .map_err(|_| "SHARELY_MAIL_FROM is not an email address".to_owned())?,
            recovery_key: Arc::new(recovery_key),
        })
    }

    /// Refuse addresses at domains that take no email, before sending a code there.
    pub fn with_domain_check(mut self) -> Result<Self, String> {
        let resolver = TokioResolver::builder_tokio().and_then(|builder| builder.build());
        self.resolver = Some(resolver.map_err(|error| error.to_string())?);
        Ok(self)
    }

    /// Whether the address can receive email, as far as its domain tells. If the name
    /// servers do not answer, it is taken to.
    pub(crate) async fn check_domain(&self, contact: &str) -> ApiResult<()> {
        let (Some(resolver), Some((_, domain))) = (&self.resolver, contact.split_once('@')) else {
            return Ok(());
        };
        let receives = tokio::time::timeout(LOOKUP_TIME, takes_email(resolver, domain));
        if receives.await.unwrap_or(true) {
            return Ok(());
        }
        Err(error(
            StatusCode::BAD_REQUEST,
            "no email can be sent to that address; check the spelling after the @",
        ))
    }

    fn code_hash(&self, purpose: Purpose, contact: &str, code: &str) -> [u8; 32] {
        let key = blake3::derive_key("sharely 2026 emailed code v1", &*self.recovery_key);
        let text = format!("{}:{contact}:{code}", purpose.name());
        *blake3::keyed_hash(&key, text.as_bytes()).as_bytes()
    }

    /// Send a new code, in place of an earlier one. To confirm an address, it waits until
    /// the mail service took the email, so that a refusal can be shown. Otherwise it returns
    /// before, so that how long it takes tells nothing.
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
        let sending = tokio::spawn(async move {
            let sent = transport.send(message).await;
            if let Err(error) = &sent {
                tracing::error!(%error, "a sign-in code could not be sent");
            }
            sent.is_ok()
        });
        if purpose == Purpose::Confirm && !sending.await.unwrap_or(false) {
            return Err(error(
                StatusCode::BAD_GATEWAY,
                "the code could not be sent; check the address, or try again later",
            ));
        }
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

/// Whether a domain names a mail server, or failing that has an address of its own
/// (RFC 5321). A lone "." as the server says that it takes none (RFC 7505).
async fn takes_email(resolver: &TokioResolver, domain: &str) -> bool {
    // With the last dot, so that no local search domain is tried.
    let Ok(name) = Name::from_utf8(format!("{domain}.")) else {
        return false;
    };
    match resolver.mx_lookup(name.clone()).await {
        Ok(found) => found
            .answers()
            .iter()
            .any(|record| matches!(&record.data, RData::MX(mx) if !mx.exchange.is_root())),
        Err(error) if error.is_nx_domain() => false,
        Err(error) if error.is_no_records_found() => match resolver.lookup_ip(name).await {
            Ok(_) => true,
            Err(error) => !error.is_no_records_found(),
        },
        Err(_) => true,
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
