//! What the server needs before it will let money change a user's plan.
//!
//! Nothing here trusts a client. A store purchase token is only accepted once the
//! server can check it with the store, and a webhook only once its signature has
//! been checked. Until those are configured the endpoints refuse, rather than
//! granting plans to whoever asks.
//!
//! - Hosted checkout webhooks: HMAC-SHA256 over `timestamp.body` with a shared
//!   secret (`SHARELY_CHECKOUT_WEBHOOK_SECRET`), sent as
//!   `Sharely-Signature: t=<unix seconds>,v1=<hex>`, accepted within five minutes.
//! - App Store and Google Play: their notifications are signed JWS and Pub/Sub push
//!   messages and their purchases are checked with each store's server API. That
//!   verification is not implemented yet, so those paths are refused.
//! - `SHARELY_PAYMENTS_SANDBOX=1` accepts unverified purchases and store webhooks.
//!   It is for local development only and is logged loudly at startup.

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

pub const SIGNATURE_HEADER: &str = "sharely-signature";
const MAX_SIGNATURE_AGE_SECONDS: i64 = 300;

#[derive(Clone, Default)]
pub struct PaymentConfig {
    pub checkout_webhook_secret: Option<Vec<u8>>,
    pub sandbox: bool,
}

impl std::fmt::Debug for PaymentConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaymentConfig")
            .field(
                "checkout_webhook_secret",
                &self.checkout_webhook_secret.as_ref().map(|_| "<set>"),
            )
            .field("sandbox", &self.sandbox)
            .finish()
    }
}

impl PaymentConfig {
    pub fn from_env() -> Self {
        Self {
            checkout_webhook_secret: std::env::var("SHARELY_CHECKOUT_WEBHOOK_SECRET")
                .ok()
                .filter(|secret| secret.len() >= 32)
                .map(String::into_bytes),
            sandbox: std::env::var("SHARELY_PAYMENTS_SANDBOX").as_deref() == Ok("1"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookCheck {
    Verified,
    /// Accepted only because sandbox mode is on.
    Sandbox,
    BadSignature,
    NotConfigured,
}

/// Decide whether a webhook body from `provider` may be processed.
pub fn check_webhook(
    config: &PaymentConfig,
    provider: &str,
    signature_header: Option<&str>,
    body: &[u8],
    now_unix: i64,
) -> WebhookCheck {
    if provider == "checkout"
        && let Some(secret) = &config.checkout_webhook_secret
    {
        return match signature_header {
            Some(header) if verify_signature(secret, header, body, now_unix) => {
                WebhookCheck::Verified
            }
            _ => WebhookCheck::BadSignature,
        };
    }
    if config.sandbox {
        WebhookCheck::Sandbox
    } else {
        WebhookCheck::NotConfigured
    }
}

/// Whether a client-submitted purchase token may change a plan.
pub fn purchases_allowed(config: &PaymentConfig) -> bool {
    // Store-side verification is not implemented; only sandbox mode accepts tokens.
    config.sandbox
}

fn verify_signature(secret: &[u8], header: &str, body: &[u8], now_unix: i64) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn configured() -> PaymentConfig {
        PaymentConfig {
            checkout_webhook_secret: Some(vec![7; 32]),
            sandbox: false,
        }
    }

    #[test]
    fn checkout_webhooks_need_a_fresh_valid_signature() {
        let config = configured();
        let body = br#"{"event_id":"e1","type":"renew"}"#;
        let header = sign_webhook(&[7; 32], body, 1_000);

        assert_eq!(
            check_webhook(&config, "checkout", Some(&header), body, 1_010),
            WebhookCheck::Verified
        );
        // Altered body, wrong secret, missing header, stale or future timestamp.
        assert_eq!(
            check_webhook(&config, "checkout", Some(&header), b"{}", 1_010),
            WebhookCheck::BadSignature
        );
        let wrong = sign_webhook(&[8; 32], body, 1_000);
        assert_eq!(
            check_webhook(&config, "checkout", Some(&wrong), body, 1_010),
            WebhookCheck::BadSignature
        );
        assert_eq!(
            check_webhook(&config, "checkout", None, body, 1_010),
            WebhookCheck::BadSignature
        );
        assert_eq!(
            check_webhook(&config, "checkout", Some(&header), body, 1_400),
            WebhookCheck::BadSignature
        );
        assert_eq!(
            check_webhook(&config, "checkout", Some(&header), body, 600),
            WebhookCheck::BadSignature
        );
    }

    #[test]
    fn unconfigured_providers_fail_closed() {
        let none = PaymentConfig::default();
        for provider in ["checkout", "storekit", "play"] {
            assert_eq!(
                check_webhook(&none, provider, None, b"{}", 0),
                WebhookCheck::NotConfigured
            );
        }
        // A checkout secret does not open the store webhooks.
        assert_eq!(
            check_webhook(&configured(), "storekit", None, b"{}", 0),
            WebhookCheck::NotConfigured
        );
        assert!(!purchases_allowed(&none));
    }

    #[test]
    fn sandbox_accepts_unverified_store_traffic_but_not_bad_checkout_signatures() {
        let sandbox = PaymentConfig {
            checkout_webhook_secret: Some(vec![7; 32]),
            sandbox: true,
        };
        assert_eq!(
            check_webhook(&sandbox, "play", None, b"{}", 0),
            WebhookCheck::Sandbox
        );
        assert_eq!(
            check_webhook(&sandbox, "checkout", Some("t=0,v1=00"), b"{}", 0),
            WebhookCheck::BadSignature
        );
        assert!(purchases_allowed(&sandbox));
    }
}
