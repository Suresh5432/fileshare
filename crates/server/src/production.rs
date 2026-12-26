//! Start-up checks for a production deployment.
//!
//! `SHARELY_ENV=production` turns settings that are only warnings in development
//! into reasons not to start: a deployment that would quietly run with a random
//! URL signing key, test-mode payments, no rate limits or public metrics fails at
//! once instead. See `docs/operations/RUNBOOK.md` and `deploy/`.

use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    Development,
    Production,
}

/// What the configuration check found. Errors stop the server.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Findings {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// The shortest metrics token accepted.
pub const MIN_METRICS_TOKEN: usize = 32;

/// Check the configuration read through `get` (the process environment in
/// `main`, a map in tests).
pub fn check(get: impl Fn(&str) -> Option<String>) -> (Environment, Findings) {
    let value = |name: &str| get(name).filter(|value| !value.is_empty());
    let mut findings = Findings::default();
    let environment = match value("SHARELY_ENV").as_deref() {
        None | Some("development") => Environment::Development,
        Some("production") => Environment::Production,
        Some(other) => {
            findings.errors.push(format!(
                "SHARELY_ENV={other:?} is not \"production\" or \"development\""
            ));
            Environment::Development
        }
    };
    let production = environment == Environment::Production;
    // Errors in production, warnings in development.
    let mut unsafe_settings: Vec<String> = Vec::new();

    match value("SHARELY_URL_SIGNING_KEY") {
        Some(key) if !is_hex_key(&key) => findings
            .errors
            .push("SHARELY_URL_SIGNING_KEY must be 64 hex characters (32 bytes)".into()),
        Some(_) => {}
        None => unsafe_settings.push(
            "SHARELY_URL_SIGNING_KEY is unset: mailbox chunk URLs use a random key and \
             break on restart or across instances"
                .into(),
        ),
    }
    if let Some(url) = value("SHARELY_SMTP_URL") {
        if value("SHARELY_MAIL_FROM").is_none()
            || !value("SHARELY_RECOVERY_KEY").is_some_and(|key| is_hex_key(&key))
        {
            findings.errors.push(
                "SHARELY_SMTP_URL needs SHARELY_MAIL_FROM and a SHARELY_RECOVERY_KEY of 64 hex \
                 characters"
                    .into(),
            );
        }
        if !url.starts_with("smtps://") && !url.contains("tls=required") {
            unsafe_settings.push(
                "SHARELY_SMTP_URL does not require TLS: use smtps:// or ?tls=required".into(),
            );
        }
    }
    if value("SHARELY_APPSTORE_ALLOW_SANDBOX").as_deref() == Some("1") {
        unsafe_settings.push(
            "SHARELY_APPSTORE_ALLOW_SANDBOX=1: App Store sandbox and TestFlight purchases \
             unlock paid plans"
                .into(),
        );
    }
    if let Some(key) = value("SHARELY_STRIPE_SECRET_KEY")
        && key.contains("_test_")
    {
        unsafe_settings.push(
            "SHARELY_STRIPE_SECRET_KEY is a test-mode key: Stripe test cards unlock paid plans"
                .into(),
        );
    }
    if value("SHARELY_PAYMENTS_SANDBOX").is_some()
        || value("SHARELY_CHECKOUT_WEBHOOK_SECRET").is_some()
    {
        findings.warnings.push(
            "SHARELY_PAYMENTS_SANDBOX and SHARELY_CHECKOUT_WEBHOOK_SECRET are no longer read; \
             configure the providers (docs/operations/RUNBOOK.md)"
                .into(),
        );
    }
    if value("SHARELY_RATE_LIMITS").as_deref() == Some("off") {
        unsafe_settings.push("SHARELY_RATE_LIMITS=off: requests are not rate limited".into());
    }
    match value("SHARELY_METRICS_TOKEN") {
        Some(token) if token.len() < MIN_METRICS_TOKEN => findings.errors.push(format!(
            "SHARELY_METRICS_TOKEN must be at least {MIN_METRICS_TOKEN} characters"
        )),
        Some(_) => {}
        None => unsafe_settings.push("SHARELY_METRICS_TOKEN is unset: /metrics is public".into()),
    }
    if production {
        findings.errors.append(&mut unsafe_settings);
    } else {
        findings.warnings.append(&mut unsafe_settings);
    }
    if production && value("SHARELY_TRUST_PROXY").as_deref() != Some("1") {
        findings.warnings.push(
            "SHARELY_TRUST_PROXY is not 1: behind the TLS proxy every client shares one \
             rate limit"
                .into(),
        );
    }
    (environment, findings)
}

fn is_hex_key(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Whether `presented` is `token`, compared without leaking where they differ.
pub fn token_matches(token: &str, presented: &str) -> bool {
    let expected = Sha256::digest(token.as_bytes());
    let actual = Sha256::digest(presented.as_bytes());
    expected
        .iter()
        .zip(actual.iter())
        .fold(0u8, |difference, (a, b)| difference | (a ^ b))
        == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    const TOKEN: &str = "a-metrics-token-of-at-least-32-characters";

    fn run(pairs: &[(&str, &str)]) -> (Environment, Findings) {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        check(|name| map.get(name).cloned())
    }

    #[test]
    fn development_only_warns() {
        let (environment, findings) = run(&[("SHARELY_APPSTORE_ALLOW_SANDBOX", "1")]);
        assert_eq!(environment, Environment::Development);
        assert!(findings.errors.is_empty());
        assert_eq!(findings.warnings.len(), 3, "{findings:?}");
    }

    #[test]
    fn a_complete_production_configuration_starts() {
        let (environment, findings) = run(&[
            ("SHARELY_ENV", "production"),
            ("SHARELY_URL_SIGNING_KEY", KEY),
            ("SHARELY_METRICS_TOKEN", TOKEN),
            ("SHARELY_TRUST_PROXY", "1"),
            ("SHARELY_RATE_LIMITS", "shared"),
            ("SHARELY_APPSTORE_ALLOW_SANDBOX", ""),
            ("SHARELY_STRIPE_SECRET_KEY", "sk_live_abc"),
        ]);
        assert_eq!(environment, Environment::Production);
        assert_eq!(findings, Findings::default());
    }

    #[test]
    fn production_refuses_unsafe_settings() {
        let (_, findings) = run(&[
            ("SHARELY_ENV", "production"),
            ("SHARELY_APPSTORE_ALLOW_SANDBOX", "1"),
            ("SHARELY_STRIPE_SECRET_KEY", "sk_test_abc"),
            ("SHARELY_RATE_LIMITS", "off"),
            ("SHARELY_SMTP_URL", "smtp://mail.example.com"),
            ("SHARELY_MAIL_FROM", "codes@example.com"),
            ("SHARELY_RECOVERY_KEY", KEY),
        ]);
        let errors = findings.errors.join("\n");
        for name in [
            "SHARELY_URL_SIGNING_KEY",
            "SHARELY_APPSTORE_ALLOW_SANDBOX",
            "SHARELY_STRIPE_SECRET_KEY",
            "SHARELY_RATE_LIMITS",
            "SHARELY_SMTP_URL",
            "SHARELY_METRICS_TOKEN",
        ] {
            assert!(errors.contains(name), "{errors}");
        }
        assert!(findings.warnings[0].contains("SHARELY_TRUST_PROXY"));
    }

    #[test]
    fn malformed_values_are_errors_everywhere() {
        let (_, findings) = run(&[
            ("SHARELY_URL_SIGNING_KEY", "not-hex"),
            ("SHARELY_METRICS_TOKEN", "short"),
            ("SHARELY_SMTP_URL", "smtps://mail.example.com"),
            ("SHARELY_MAIL_FROM", "codes@example.com"),
        ]);
        assert_eq!(findings.errors.len(), 3, "{findings:?}");
        let (_, findings) = run(&[("SHARELY_ENV", "prod")]);
        assert!(findings.errors[0].contains("SHARELY_ENV"));
    }

    #[test]
    fn tokens_compare_exactly() {
        assert!(token_matches(TOKEN, TOKEN));
        assert!(!token_matches(TOKEN, &TOKEN[1..]));
        assert!(!token_matches(TOKEN, ""));
    }
}
