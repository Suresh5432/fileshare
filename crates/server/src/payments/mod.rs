//! Paid plans: who pays, through which provider, and what that unlocks.
//!
//! Three providers feed one entitlement per account (`docs/build-design.md`):
//!
//! - **Stripe** for web and desktop: the server opens a hosted Checkout or
//!   Customer Portal session and learns the outcome from signed webhooks
//!   (`POST /webhooks/stripe`). See [`stripe`].
//! - **Google Play** for Android: the app buys with Play Billing and submits the
//!   purchase token; the server checks it with the Play Developer API and follows
//!   Real-time Developer Notifications pushed by Pub/Sub (`POST /webhooks/play`).
//!   See [`play`].
//! - **The App Store** for iOS and macOS: the app buys with StoreKit 2 and submits
//!   the signed transaction; the server checks Apple's certificate chain and
//!   follows App Store Server Notifications V2 (`POST /webhooks/storekit`). See
//!   [`appstore`].
//!
//! Nothing here trusts a client or an unsigned message. A provider that is not
//! configured refuses its purchases and webhooks. Whatever the source, a change
//! goes through [`lifecycle::apply`], which records the subscription and works
//! out the account's entitlement again from all of its subscriptions, so
//! replays, out-of-order events and several subscriptions at once all end in the
//! same place. [`reconcile`] re-checks live subscriptions with their provider and
//! retries events whose processing failed.

pub mod appstore;
pub mod google;
pub mod lifecycle;
pub mod play;
pub mod reconcile;
pub mod routes;
pub mod stripe;
mod time;

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

pub use lifecycle::{SubState, SubscriptionUpdate};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Signed webhook timestamps are accepted within five minutes either way.
const MAX_SIGNATURE_AGE_SECONDS: i64 = 300;

/// Which providers are configured. Each is optional; one that is missing
/// refuses its purchases and webhooks.
#[derive(Clone, Default)]
pub struct PaymentConfig {
    pub stripe: Option<stripe::StripeConfig>,
    pub play: Option<play::PlayConfig>,
    pub appstore: Option<appstore::AppStoreConfig>,
}

impl std::fmt::Debug for PaymentConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaymentConfig")
            .field("stripe", &self.stripe.is_some())
            .field("play", &self.play.is_some())
            .field("appstore", &self.appstore.is_some())
            .finish()
    }
}

impl PaymentConfig {
    /// Read every provider's settings from the environment. A provider that is
    /// partly configured is an error, not a silent refusal.
    pub fn from_env() -> Result<Self> {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        Ok(Self {
            stripe: stripe::StripeConfig::from_env(&var).context("Stripe configuration")?,
            play: play::PlayConfig::from_env(&var).context("Google Play configuration")?,
            appstore: appstore::AppStoreConfig::from_env(&var)
                .context("App Store configuration")?,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.stripe.is_none() && self.play.is_none() && self.appstore.is_none()
    }
}

/// The configured providers and the HTTP client they share. Cheap to clone.
#[derive(Clone, Default)]
pub struct Payments {
    pub(crate) stripe: Option<Arc<stripe::Stripe>>,
    pub(crate) play: Option<Arc<play::Play>>,
    pub(crate) appstore: Option<Arc<appstore::AppStore>>,
}

impl std::fmt::Debug for Payments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Payments")
            .field("stripe", &self.stripe.is_some())
            .field("play", &self.play.is_some())
            .field("appstore", &self.appstore.is_some())
            .finish()
    }
}

impl Payments {
    /// Build the providers in `config`. With an empty config every purchase and
    /// webhook is refused.
    pub fn new(config: PaymentConfig) -> Result<Self> {
        if config.is_empty() {
            return Ok(Self::default());
        }
        let client = http_client()?;
        Ok(Self {
            stripe: config
                .stripe
                .map(|config| Arc::new(stripe::Stripe::new(config, client.clone()))),
            play: config
                .play
                .map(|config| play::Play::new(config, client.clone()).map(Arc::new))
                .transpose()?,
            appstore: config
                .appstore
                .map(|config| appstore::AppStore::new(config, client.clone()).map(Arc::new))
                .transpose()?,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.stripe.is_none() && self.play.is_none() && self.appstore.is_none()
    }

    /// Add the configured product ids to `billing_products`, so a purchase of
    /// one of them maps to a plan.
    pub async fn register_products(&self, pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
        let mut products: Vec<(&str, &str, &str)> = Vec::new();
        if let Some(stripe) = &self.stripe {
            products.push((stripe::PROVIDER, &stripe.config.price_id, "paid"));
        }
        if let Some(play) = &self.play {
            for product in &play.config.product_ids {
                products.push((play::PROVIDER, product, "paid"));
            }
        }
        if let Some(appstore) = &self.appstore {
            for product in &appstore.config.product_ids {
                products.push((appstore::PROVIDER, product, "paid"));
            }
        }
        for (provider, product_id, plan_id) in products {
            sqlx::query(
                "INSERT INTO billing_products (provider, product_id, plan_id) VALUES ($1, $2, $3)
                 ON CONFLICT (provider, product_id) DO NOTHING",
            )
            .bind(provider)
            .bind(product_id)
            .bind(plan_id)
            .execute(pool)
            .await?;
        }
        Ok(())
    }
}

/// The client every provider call goes through: rustls with ring and the
/// webpki roots, as in `push`.
pub(crate) fn http_client() -> Result<reqwest::Client> {
    // ring, as in `push`: aws-lc-rs is not built anywhere in the workspace.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .context("TLS setup")?
        .with_root_certificates(roots)
        .with_no_client_auth();
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .timeout(REQUEST_TIMEOUT)
        .build()
        .context("HTTP client")
}

/// Why a payment request or event was not applied.
#[derive(Debug)]
pub enum PaymentError {
    /// The provider is not configured on this server.
    NotConfigured,
    /// A webhook or push whose signature or token does not check out.
    Unauthenticated,
    /// The request or event is malformed or fails verification.
    Invalid(&'static str),
    /// The purchase belongs to another account.
    NotYours,
    /// The request conflicts with the account's current state.
    Conflict(&'static str),
    /// Nothing to act on, such as a portal for an account that never paid.
    NotFound(&'static str),
    /// The provider could not be reached or answered with an error. Retry later.
    Provider(String),
    Database(sqlx::Error),
}

impl PaymentError {
    /// Whether trying again later may succeed.
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            Self::Provider(_) | Self::Database(_) | Self::NotConfigured
        )
    }
}

/// The answer to give a provider for a stored event: an error it should
/// redeliver for, or success once retrying cannot help (the failure is kept on
/// the event for an operator).
pub(crate) fn settle(outcome: Result<(), PaymentError>) -> Result<(), PaymentError> {
    match outcome {
        Err(error) if !error.retryable() => {
            tracing::warn!(%error, "payment event not applied");
            Ok(())
        }
        other => other,
    }
}

impl From<sqlx::Error> for PaymentError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl std::fmt::Display for PaymentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotConfigured => write!(f, "provider is not configured"),
            Self::Unauthenticated => write!(f, "signature or token does not verify"),
            Self::Invalid(why) => write!(f, "invalid: {why}"),
            Self::NotYours => write!(f, "purchase belongs to another account"),
            Self::Conflict(why) => write!(f, "conflict: {why}"),
            Self::NotFound(why) => write!(f, "not found: {why}"),
            Self::Provider(why) => write!(f, "provider error: {why}"),
            Self::Database(error) => write!(f, "database: {error}"),
        }
    }
}

/// Check a `t=<unix seconds>,v1=<hex>` signature header: HMAC-SHA256 over
/// `timestamp.body`, as Stripe signs its webhooks.
pub fn verify_signature(secret: &[u8], header: &str, body: &[u8], now_unix: i64) -> bool {
    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", value)) => timestamp = value.parse::<i64>().ok(),
            Some(("v1", value)) => signatures.push(value),
            _ => {}
        }
    }
    let Some(timestamp) = timestamp else {
        return false;
    };
    if (now_unix - timestamp).abs() > MAX_SIGNATURE_AGE_SECONDS {
        return false;
    }
    signatures.into_iter().any(|signature| {
        let Some(expected) = crate::accounts::unhex(signature) else {
            return false;
        };
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret) else {
            return false;
        };
        mac.update(timestamp.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        // Constant-time comparison.
        mac.verify_slice(&expected).is_ok()
    })
}

/// Produce a signature header; used by tests and by operators replaying events.
pub fn sign_webhook(secret: &[u8], body: &[u8], timestamp: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!(
        "t={timestamp},v1={}",
        crate::accounts::hex(&mac.finalize().into_bytes())
    )
}

/// The account id the Android app passes to Play Billing as
/// `obfuscatedAccountId`: 64 hex characters, Play's limit, derived from the user
/// id so Google never sees it.
pub fn play_account_id(user_id: &str) -> String {
    let digest = Sha256::new()
        .chain_update(b"sharely play account\0")
        .chain_update(user_id.as_bytes())
        .finalize();
    crate::accounts::hex(&digest)
}

/// The `appAccountToken` the Apple apps pass to StoreKit: a UUID (version 4
/// layout) derived from the user id. Apple returns it lowercased in every signed
/// transaction.
pub fn app_account_token(user_id: &str) -> String {
    let digest = Sha256::new()
        .chain_update(b"sharely storekit account\0")
        .chain_update(user_id.as_bytes())
        .finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = crate::accounts::hex(&bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

/// `https://` URLs, or `http://` to the local machine for development.
pub(crate) fn valid_redirect_url(url: &str) -> bool {
    if url.len() > 2048 || url.chars().any(char::is_whitespace) {
        return false;
    }
    if let Some(rest) = url.strip_prefix("https://") {
        return !rest.is_empty() && !rest.starts_with('/');
    }
    url.strip_prefix("http://").is_some_and(|rest| {
        ["localhost", "127.0.0.1", "[::1]"].iter().any(|host| {
            rest.strip_prefix(host)
                .is_some_and(|after| after.is_empty() || after.starts_with([':', '/']))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhooks_need_a_fresh_valid_signature() {
        let secret = b"whsec_test_secret";
        let body = br#"{"id":"evt_1"}"#;
        let header = sign_webhook(secret, body, 1_000);
        assert!(verify_signature(secret, &header, body, 1_010));
        // Altered body, wrong secret, stale or future timestamp, no signature.
        assert!(!verify_signature(secret, &header, b"{}", 1_010));
        assert!(!verify_signature(b"other", &header, body, 1_010));
        assert!(!verify_signature(secret, &header, body, 1_400));
        assert!(!verify_signature(secret, &header, body, 600));
        assert!(!verify_signature(secret, "t=1000", body, 1_000));
        assert!(!verify_signature(secret, "", body, 1_000));
    }

    #[test]
    fn any_of_several_signatures_may_match() {
        // Stripe sends one v1 per active secret while a secret is being rolled.
        let secret = b"new";
        let good = sign_webhook(secret, b"x", 5);
        let (_, good_v1) = good.split_once(',').unwrap();
        let header = format!("t=5,v1={},{good_v1}", "00".repeat(32));
        assert!(verify_signature(secret, &header, b"x", 5));
    }

    #[test]
    fn account_identifiers_are_stable_and_shaped_for_each_store() {
        let user = "ab".repeat(32);
        let play = play_account_id(&user);
        assert_eq!(play.len(), 64);
        assert_eq!(play, play_account_id(&user));
        assert_ne!(play, play_account_id(&"cd".repeat(32)));

        let token = app_account_token(&user);
        assert_eq!(token.len(), 36);
        assert_eq!(token.as_bytes()[14], b'4');
        assert!(matches!(token.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
        assert_eq!(token, token.to_ascii_lowercase());
    }

    #[test]
    fn redirects_must_be_https_or_local() {
        assert!(valid_redirect_url("https://sharely.example/billing/done"));
        assert!(valid_redirect_url("http://localhost:8080/done"));
        assert!(!valid_redirect_url("http://localhost.evil.example/done"));
        assert!(!valid_redirect_url("http://sharely.example/done"));
        assert!(!valid_redirect_url("javascript:alert(1)"));
        assert!(!valid_redirect_url("https:///path"));
        assert!(!valid_redirect_url("https://a.example/ x"));
    }
}
