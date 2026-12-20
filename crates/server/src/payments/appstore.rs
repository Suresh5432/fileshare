//! App Store subscriptions (StoreKit 2), for the iOS and macOS apps.
//!
//! The app buys with StoreKit 2, passing [`super::app_account_token`] as the
//! `appAccountToken`, and submits the transaction's JWS representation to
//! `POST /billing/purchases`. Apple signs every transaction, renewal info and
//! notification as a JWS whose `x5c` header carries the signing certificate,
//! Apple's intermediate and Apple Root CA - G3. The server accepts one only if
//! that chain ends in the root it was configured with, each certificate signs
//! the next and is in date, the intermediate and leaf carry Apple's marker
//! extensions, and the leaf's key signs the JWS.
//!
//! App Store Server Notifications V2 reach `POST /webhooks/storekit` as a signed
//! payload, checked the same way. With an App Store Connect API key, the server
//! also asks the App Store Server API for a subscription's current status when
//! a purchase is submitted and during reconciliation.
//!
//! Settings: `SHARELY_APPSTORE_BUNDLE_ID`, `SHARELY_APPSTORE_ROOT_CERT_FILE`
//! (Apple Root CA - G3, `AppleRootCA-G3.cer` from
//! <https://www.apple.com/certificateauthority/>, DER or PEM). Optional:
//! `SHARELY_APPSTORE_PRODUCT_IDS` (comma-separated, default `paid.monthly`),
//! `SHARELY_APPSTORE_APP_APPLE_ID` (checked on production notifications),
//! `SHARELY_APPSTORE_ALLOW_SANDBOX=1` (sandbox and TestFlight purchases unlock
//! the plan; development only), and an In-App Purchase API key:
//! `SHARELY_APPSTORE_KEY_FILE`, `SHARELY_APPSTORE_KEY_ID`,
//! `SHARELY_APPSTORE_ISSUER_ID`.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sqlx::PgPool;
use x509_parser::prelude::*;

use super::lifecycle::{self, SubState, SubscriptionUpdate};
use super::{PaymentError, unix_now};

pub const PROVIDER: &str = "storekit";
pub const API: &str = "https://api.storekit.itunes.apple.com";
pub const SANDBOX_API: &str = "https://api.storekit-sandbox.itunes.apple.com";
/// Apple's marker on the certificate that signs App Store receipts and JWS.
const LEAF_MARKER: &str = "1.2.840.113635.100.6.11.1";
/// Apple's marker on the WWDR intermediate.
const INTERMEDIATE_MARKER: &str = "1.2.840.113635.100.6.2.1";
const API_TOKEN_LIFETIME: Duration = Duration::from_secs(15 * 60);

/// An In-App Purchase key from App Store Connect, for the App Store Server API.
#[derive(Clone)]
pub struct AppStoreApiKey {
    /// The `.p8` key, PKCS#8 PEM.
    pub key_pem: String,
    pub key_id: String,
    pub issuer_id: String,
}

#[derive(Clone)]
pub struct AppStoreConfig {
    pub bundle_id: String,
    /// Trusted roots, DER. Apple Root CA - G3 in production.
    pub root_certificates: Vec<Vec<u8>>,
    pub product_ids: Vec<String>,
    /// Accept `Sandbox` (and TestFlight) transactions, not only `Production`.
    pub allow_sandbox: bool,
    pub app_apple_id: Option<i64>,
    pub api_key: Option<AppStoreApiKey>,
    /// The App Store Server API; tests point these elsewhere.
    pub api_base: String,
    pub sandbox_api_base: String,
}

impl AppStoreConfig {
    pub(crate) fn from_env(var: &impl Fn(&str) -> Option<String>) -> Result<Option<Self>> {
        let bundle_id = var("SHARELY_APPSTORE_BUNDLE_ID");
        let root_file = var("SHARELY_APPSTORE_ROOT_CERT_FILE");
        let (bundle_id, root_file) = match (bundle_id, root_file) {
            (None, None) => {
                if var("SHARELY_APPSTORE_KEY_FILE").is_some() {
                    bail!("SHARELY_APPSTORE_KEY_FILE needs SHARELY_APPSTORE_BUNDLE_ID");
                }
                return Ok(None);
            }
            (Some(bundle_id), Some(root_file)) => (bundle_id, root_file),
            _ => {
                bail!("SHARELY_APPSTORE_BUNDLE_ID and SHARELY_APPSTORE_ROOT_CERT_FILE go together")
            }
        };
        let root = std::fs::read(&root_file)
            .with_context(|| format!("read SHARELY_APPSTORE_ROOT_CERT_FILE {root_file}"))?;
        let root = certificate_der(&root).context("SHARELY_APPSTORE_ROOT_CERT_FILE")?;
        let api_key = match (
            var("SHARELY_APPSTORE_KEY_FILE"),
            var("SHARELY_APPSTORE_KEY_ID"),
            var("SHARELY_APPSTORE_ISSUER_ID"),
        ) {
            (None, None, None) => None,
            (Some(file), Some(key_id), Some(issuer_id)) => Some(AppStoreApiKey {
                key_pem: std::fs::read_to_string(&file)
                    .with_context(|| format!("read SHARELY_APPSTORE_KEY_FILE {file}"))?,
                key_id,
                issuer_id,
            }),
            _ => bail!(
                "SHARELY_APPSTORE_KEY_FILE, SHARELY_APPSTORE_KEY_ID and \
                 SHARELY_APPSTORE_ISSUER_ID go together"
            ),
        };
        let app_apple_id = match var("SHARELY_APPSTORE_APP_APPLE_ID") {
            Some(id) => Some(id.parse().context("SHARELY_APPSTORE_APP_APPLE_ID")?),
            None => None,
        };
        Ok(Some(Self {
            bundle_id,
            root_certificates: vec![root],
            product_ids: var("SHARELY_APPSTORE_PRODUCT_IDS")
                .unwrap_or_else(|| "paid.monthly".into())
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .collect(),
            allow_sandbox: var("SHARELY_APPSTORE_ALLOW_SANDBOX").as_deref() == Some("1"),
            app_apple_id,
            api_key,
            api_base: API.into(),
            sandbox_api_base: SANDBOX_API.into(),
        }))
    }
}

/// A certificate file as DER, from DER or PEM.
fn certificate_der(bytes: &[u8]) -> Result<Vec<u8>> {
    let der = match std::str::from_utf8(bytes) {
        Ok(text) if text.contains("-----BEGIN CERTIFICATE-----") => {
            let body: String = text
                .lines()
                .skip_while(|line| !line.starts_with("-----BEGIN CERTIFICATE-----"))
                .skip(1)
                .take_while(|line| !line.starts_with("-----END"))
                .collect();
            STANDARD.decode(body.trim()).context("certificate PEM")?
        }
        _ => bytes.to_vec(),
    };
    parse_x509_certificate(&der).context("not an X.509 certificate")?;
    Ok(der)
}

pub struct AppStore {
    pub(crate) config: AppStoreConfig,
    client: reqwest::Client,
    api_key: Option<p256::ecdsa::SigningKey>,
    api_token: Mutex<Option<(String, Instant)>>,
}

impl AppStore {
    pub fn new(config: AppStoreConfig, client: reqwest::Client) -> Result<Self> {
        let api_key = match &config.api_key {
            Some(key) => {
                use p256::pkcs8::DecodePrivateKey;
                Some(
                    p256::ecdsa::SigningKey::from_pkcs8_pem(&key.key_pem)
                        .context("the App Store API key is not a PKCS#8 P-256 key")?,
                )
            }
            None => None,
        };
        if config.root_certificates.is_empty() {
            bail!("no App Store root certificate");
        }
        Ok(Self {
            config,
            client,
            api_key,
            api_token: Mutex::new(None),
        })
    }

    /// A signed transaction the app submitted for `user_id`.
    pub async fn submit(
        &self,
        pool: &PgPool,
        user_id: &str,
        signed_transaction: &str,
    ) -> Result<(), PaymentError> {
        let transaction = self.verify_jws(signed_transaction, unix_now())?;
        let token = super::app_account_token(user_id);
        match transaction["appAccountToken"].as_str() {
            Some(bound) if bound.eq_ignore_ascii_case(&token) => {}
            Some(_) => return Err(PaymentError::NotYours),
            None => return Err(PaymentError::Invalid("purchase is not bound to an account")),
        }
        lifecycle::link_customer(pool, PROVIDER, &token, user_id).await?;
        let original = transaction["originalTransactionId"]
            .as_str()
            .ok_or(PaymentError::Invalid("transaction id"))?;
        // The Server API knows the renewal state the transaction alone does not.
        if self.api_key.is_some() {
            match self.status(original).await {
                Ok(Some((latest, renewal))) => {
                    let update = self.update(&latest, renewal.as_ref(), user_id, unix_now())?;
                    return lifecycle::apply(pool, &update).await;
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%error, "App Store Server API unavailable; using the transaction")
                }
            }
        }
        let update = self.update(&transaction, None, user_id, unix_now())?;
        lifecycle::apply(pool, &update).await
    }

    /// A notification delivered to `/webhooks/storekit`.
    pub async fn receive_notification(
        &self,
        pool: &PgPool,
        body: &[u8],
    ) -> Result<(), PaymentError> {
        let body: Value =
            serde_json::from_slice(body).map_err(|_| PaymentError::Invalid("notification body"))?;
        let signed = body["signedPayload"]
            .as_str()
            .ok_or(PaymentError::Invalid("notification body"))?;
        let notification = self
            .verify_jws(signed, unix_now())
            .map_err(|_| PaymentError::Unauthenticated)?;
        let event_id = notification["notificationUUID"]
            .as_str()
            .ok_or(PaymentError::Invalid("notification id"))?
            .to_owned();
        if !lifecycle::record_event(pool, PROVIDER, &event_id, &notification).await? {
            return Ok(());
        }
        let outcome = self.process(pool, &notification).await;
        lifecycle::finish_event(pool, PROVIDER, &event_id, outcome.as_ref().map(|_| ())).await?;
        super::settle(outcome)
    }

    /// Act on a verified notification payload.
    pub async fn process(&self, pool: &PgPool, notification: &Value) -> Result<(), PaymentError> {
        if notification["notificationType"] == "TEST" {
            return Ok(());
        }
        let data = &notification["data"];
        if data["bundleId"].as_str() != Some(self.config.bundle_id.as_str()) {
            return Err(PaymentError::Invalid("notification for another app"));
        }
        if data["environment"] == "Production"
            && let Some(app_apple_id) = self.config.app_apple_id
            && data["appAppleId"].as_i64() != Some(app_apple_id)
        {
            return Err(PaymentError::Invalid("notification for another app"));
        }
        let Some(signed_transaction) = data["signedTransactionInfo"].as_str() else {
            return Ok(());
        };
        let now = unix_now();
        let transaction = self.verify_jws(signed_transaction, now)?;
        let renewal = match data["signedRenewalInfo"].as_str() {
            Some(signed) => Some(self.verify_jws(signed, now)?),
            None => None,
        };
        let Some(user_id) = self.owner(pool, &transaction).await? else {
            tracing::info!("App Store notification for a purchase not yet linked to an account");
            return Ok(());
        };
        let update = self.update(&transaction, renewal.as_ref(), &user_id, now)?;
        lifecycle::apply(pool, &update).await
    }

    /// Ask the App Store Server API for a subscription's state and apply it.
    /// Without an API key there is nothing to ask; the stored expiry still ends
    /// the plan on time.
    pub async fn sync(
        &self,
        pool: &PgPool,
        original_transaction_id: &str,
    ) -> Result<(), PaymentError> {
        if self.api_key.is_none() {
            return Ok(());
        }
        let Some((transaction, renewal)) = self.status(original_transaction_id).await? else {
            return Ok(());
        };
        let Some(user_id) = self.owner(pool, &transaction).await? else {
            return Ok(());
        };
        let update = self.update(&transaction, renewal.as_ref(), &user_id, unix_now())?;
        lifecycle::apply(pool, &update).await
    }

    /// The account a transaction belongs to: the one it is recorded for, or the
    /// one its appAccountToken names.
    async fn owner(
        &self,
        pool: &PgPool,
        transaction: &Value,
    ) -> Result<Option<String>, PaymentError> {
        let original = transaction["originalTransactionId"]
            .as_str()
            .ok_or(PaymentError::Invalid("transaction id"))?;
        let known: Option<String> = sqlx::query_scalar(
            "SELECT user_id FROM billing_subscriptions WHERE provider = $1 AND provider_ref = $2",
        )
        .bind(PROVIDER)
        .bind(original)
        .fetch_optional(pool)
        .await?;
        if known.is_some() {
            return Ok(known);
        }
        match transaction["appAccountToken"].as_str() {
            Some(token) => {
                Ok(lifecycle::customer_user(pool, PROVIDER, &token.to_ascii_lowercase()).await?)
            }
            None => Ok(None),
        }
    }

    /// The subscription state a verified transaction (and renewal info) describes.
    fn update(
        &self,
        transaction: &Value,
        renewal: Option<&Value>,
        user_id: &str,
        now: i64,
    ) -> Result<SubscriptionUpdate, PaymentError> {
        if transaction["bundleId"].as_str() != Some(self.config.bundle_id.as_str()) {
            return Err(PaymentError::Invalid("transaction for another app"));
        }
        match transaction["environment"].as_str() {
            Some("Production") => {}
            Some("Sandbox") if self.config.allow_sandbox => {}
            _ => return Err(PaymentError::Invalid("sandbox purchases are not accepted")),
        }
        if transaction["type"] != "Auto-Renewable Subscription" {
            return Err(PaymentError::Invalid("not a subscription"));
        }
        let original = transaction["originalTransactionId"]
            .as_str()
            .ok_or(PaymentError::Invalid("transaction id"))?;
        let product_id = transaction["productId"]
            .as_str()
            .ok_or(PaymentError::Invalid("product id"))?;
        let millis = |value: &Value| value.as_i64().map(|ms| ms / 1000);
        let expires = millis(&transaction["expiresDate"]);
        let auto_renew = renewal
            .and_then(|renewal| renewal["autoRenewStatus"].as_i64())
            .map(|status| status == 1);
        let grace_end = renewal.and_then(|renewal| millis(&renewal["gracePeriodExpiresDate"]));
        let retrying = renewal.is_some_and(|renewal| renewal["isInBillingRetryPeriod"] == true);
        let (state, period_end) = if transaction
            .get("revocationDate")
            .is_some_and(|v| !v.is_null())
        {
            (SubState::Revoked, expires)
        } else if expires.is_some_and(|end| end > now) {
            let state = if auto_renew == Some(false) {
                SubState::Canceled
            } else {
                SubState::Active
            };
            (state, expires)
        } else if let Some(grace_end) = grace_end.filter(|end| *end > now) {
            (SubState::Grace, Some(grace_end))
        } else if retrying {
            (SubState::OnHold, expires)
        } else {
            (SubState::Expired, expires)
        };
        Ok(SubscriptionUpdate {
            provider: PROVIDER,
            provider_ref: original.to_owned(),
            user_id: user_id.to_owned(),
            product_id: product_id.to_owned(),
            state,
            period_end,
            auto_renew,
            // Each renewal is a new transaction with a later purchase date, so an
            // older transaction arriving late cannot shorten the period.
            observed_at: millis(&transaction["purchaseDate"]).unwrap_or(now),
        })
    }

    /// Check a JWS Apple signed and return its payload.
    pub fn verify_jws(&self, jws: &str, now: i64) -> Result<Value, PaymentError> {
        verify_apple_jws(jws, &self.config.root_certificates, now)
    }

    /// `GET /inApps/v1/subscriptions/{id}`: the latest transaction and renewal
    /// info of the subscription, verified.
    async fn status(&self, original: &str) -> Result<Option<(Value, Option<Value>)>, PaymentError> {
        if original.is_empty() || !original.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(PaymentError::Invalid("transaction id"));
        }
        let mut bases = vec![self.config.api_base.as_str()];
        if self.config.allow_sandbox {
            bases.push(self.config.sandbox_api_base.as_str());
        }
        for base in bases {
            let token = self.api_token()?;
            let response = self
                .client
                .get(format!("{base}/inApps/v1/subscriptions/{original}"))
                .bearer_auth(token)
                .send()
                .await
                .map_err(|error| PaymentError::Provider(format!("App Store: {error}")))?;
            match response.status().as_u16() {
                200 => {}
                // Not in this environment; try the sandbox if allowed.
                404 => continue,
                401 => {
                    *self.api_token.lock().expect("token cache") = None;
                    return Err(PaymentError::Provider(
                        "App Store refused the API token".into(),
                    ));
                }
                status => {
                    return Err(PaymentError::Provider(format!(
                        "App Store answered {status}"
                    )));
                }
            }
            let body: Value = response
                .json()
                .await
                .map_err(|error| PaymentError::Provider(format!("App Store: {error}")))?;
            let now = unix_now();
            for group in body["data"].as_array().into_iter().flatten() {
                for last in group["lastTransactions"].as_array().into_iter().flatten() {
                    if last["originalTransactionId"].as_str() != Some(original) {
                        continue;
                    }
                    let transaction = self.verify_jws(
                        last["signedTransactionInfo"]
                            .as_str()
                            .ok_or(PaymentError::Invalid("transaction"))?,
                        now,
                    )?;
                    let renewal = match last["signedRenewalInfo"].as_str() {
                        Some(signed) => Some(self.verify_jws(signed, now)?),
                        None => None,
                    };
                    return Ok(Some((transaction, renewal)));
                }
            }
            return Ok(None);
        }
        Ok(None)
    }

    /// A bearer token for the App Store Server API, renewed before it expires.
    fn api_token(&self) -> Result<String, PaymentError> {
        let (Some(key), Some(config)) = (&self.api_key, &self.config.api_key) else {
            return Err(PaymentError::NotConfigured);
        };
        let mut cached = self.api_token.lock().expect("token cache");
        if let Some((token, until)) = cached.as_ref()
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let now = unix_now();
        let header = json!({ "alg": "ES256", "kid": config.key_id, "typ": "JWT" });
        let claims = json!({
            "iss": config.issuer_id,
            "iat": now,
            "exp": now + 20 * 60,
            "aud": "appstoreconnect-v1",
            "bid": self.config.bundle_id,
        });
        let signing_input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let signature: p256::ecdsa::Signature = {
            use p256::ecdsa::signature::Signer;
            key.sign(signing_input.as_bytes())
        };
        let token = format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(signature.to_bytes())
        );
        *cached = Some((token.clone(), Instant::now() + API_TOKEN_LIFETIME));
        Ok(token)
    }
}

/// Verify an Apple-signed JWS against `roots` at `now` and return its payload.
pub fn verify_apple_jws(jws: &str, roots: &[Vec<u8>], now: i64) -> Result<Value, PaymentError> {
    let invalid = || PaymentError::Invalid("signed transaction");
    let mut parts = jws.split('.');
    let (Some(header_b64), Some(payload_b64), Some(signature_b64), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(invalid());
    };
    let decode = |part: &str| URL_SAFE_NO_PAD.decode(part.trim_end_matches('='));
    let header: Value = decode(header_b64)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(invalid)?;
    if header["alg"] != "ES256" {
        return Err(invalid());
    }
    let chain: Vec<Vec<u8>> = header["x5c"]
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .map(|entry| entry.as_str().and_then(|text| STANDARD.decode(text).ok()))
        .collect::<Option<_>>()
        .ok_or_else(invalid)?;
    let [leaf_der, intermediate_der, root_der] = chain.as_slice() else {
        return Err(invalid());
    };
    if !roots.iter().any(|root| root == root_der) {
        return Err(invalid());
    }
    fn parse(der: &[u8]) -> Option<X509Certificate<'_>> {
        parse_x509_certificate(der).map(|(_, cert)| cert).ok()
    }
    let (Some(leaf), Some(intermediate), Some(root)) =
        (parse(leaf_der), parse(intermediate_der), parse(root_der))
    else {
        return Err(invalid());
    };
    let at = ASN1Time::from_timestamp(now).map_err(|_| invalid())?;
    let chain_ok = [&leaf, &intermediate, &root]
        .iter()
        .all(|cert| cert.validity().is_valid_at(at))
        && intermediate.issuer().as_raw() == root.subject().as_raw()
        && leaf.issuer().as_raw() == intermediate.subject().as_raw()
        && intermediate
            .verify_signature(Some(root.public_key()))
            .is_ok()
        && leaf
            .verify_signature(Some(intermediate.public_key()))
            .is_ok()
        && matches!(intermediate.basic_constraints(), Ok(Some(constraints)) if constraints.value.ca)
        && has_extension(&intermediate, INTERMEDIATE_MARKER)
        && has_extension(&leaf, LEAF_MARKER);
    if !chain_ok {
        return Err(invalid());
    }
    let signature = decode(signature_b64).map_err(|_| invalid())?;
    let signed_by_leaf = {
        use p256::ecdsa::signature::Verifier;
        let key =
            p256::ecdsa::VerifyingKey::from_sec1_bytes(&leaf.public_key().subject_public_key.data);
        let signature = p256::ecdsa::Signature::from_slice(&signature);
        match (key, signature) {
            (Ok(key), Ok(signature)) => key
                .verify(format!("{header_b64}.{payload_b64}").as_bytes(), &signature)
                .is_ok(),
            _ => false,
        }
    };
    if !signed_by_leaf {
        return Err(invalid());
    }
    decode(payload_b64)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(invalid)
}

fn has_extension(cert: &X509Certificate<'_>, oid: &str) -> bool {
    cert.extensions()
        .iter()
        .any(|extension| extension.oid.to_id_string() == oid)
}
