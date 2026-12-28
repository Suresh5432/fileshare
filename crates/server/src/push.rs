//! Push delivery to Firebase Cloud Messaging (Android) and the Apple Push
//! Notification service (iOS and macOS).
//!
//! Pushes are content-free wake-ups: the payload says what kind of thing is
//! waiting (a mailbox share, a chat message or request, a clipboard item, a document
//! change), and the app
//! fetches it with its own sign-in. Configure either provider or both:
//!
//! - FCM: `SHARELY_FCM_SERVICE_ACCOUNT_FILE`, a Google service-account JSON key
//!   with the Firebase Cloud Messaging API enabled.
//! - APNs: `SHARELY_APNS_KEY_FILE` (the `.p8` token-signing key),
//!   `SHARELY_APNS_KEY_ID`, `SHARELY_APNS_TEAM_ID`, `SHARELY_APNS_TOPIC` (the app's
//!   bundle id), and `SHARELY_APNS_SANDBOX=1` for development builds.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::workers::{PushError, PushSender};

const FCM_SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
const FCM_ENDPOINT: &str = "https://fcm.googleapis.com";
const APNS_ENDPOINT: &str = "https://api.push.apple.com";
const APNS_SANDBOX_ENDPOINT: &str = "https://api.sandbox.push.apple.com";
/// APNs refuses provider tokens older than an hour and throttles ones renewed
/// more often than every 20 minutes.
const APNS_TOKEN_LIFETIME: Duration = Duration::from_secs(40 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Firebase Cloud Messaging, from a service-account key.
#[derive(Clone)]
pub struct FcmConfig {
    pub project_id: String,
    pub client_email: String,
    /// The service account's RSA private key, PKCS#8 PEM.
    pub private_key_pem: String,
    /// Where access tokens are issued, from the key file.
    pub token_uri: String,
    /// `https://fcm.googleapis.com`; tests point it elsewhere.
    pub endpoint: String,
}

#[derive(Deserialize)]
struct ServiceAccount {
    project_id: String,
    client_email: String,
    private_key: String,
    token_uri: String,
}

impl FcmConfig {
    /// Read a Google service-account JSON key.
    pub fn from_service_account(json: &str) -> Result<Self> {
        let account: ServiceAccount =
            serde_json::from_str(json).context("not a service-account key")?;
        Ok(Self {
            project_id: account.project_id,
            client_email: account.client_email,
            private_key_pem: account.private_key,
            token_uri: account.token_uri,
            endpoint: FCM_ENDPOINT.into(),
        })
    }
}

/// Apple Push Notification service, with token-based authentication.
#[derive(Clone)]
pub struct ApnsConfig {
    /// The `.p8` key, PKCS#8 PEM.
    pub key_pem: String,
    pub key_id: String,
    pub team_id: String,
    /// The app's bundle id.
    pub topic: String,
    /// `https://api.push.apple.com`, or the sandbox for development builds.
    pub endpoint: String,
}

/// Which providers to deliver through.
#[derive(Clone, Default)]
pub struct PushConfig {
    pub fcm: Option<FcmConfig>,
    pub apns: Option<ApnsConfig>,
}

impl PushConfig {
    /// Read the configuration from the environment; see the module docs.
    pub fn from_env() -> Result<Self> {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let fcm = match var("SHARELY_FCM_SERVICE_ACCOUNT_FILE") {
            Some(path) => {
                let json = std::fs::read_to_string(&path)
                    .with_context(|| format!("read SHARELY_FCM_SERVICE_ACCOUNT_FILE {path}"))?;
                Some(FcmConfig::from_service_account(&json)?)
            }
            None => None,
        };
        let apns = match var("SHARELY_APNS_KEY_FILE") {
            Some(path) => {
                let key_pem = std::fs::read_to_string(&path)
                    .with_context(|| format!("read SHARELY_APNS_KEY_FILE {path}"))?;
                let required = |name: &str| {
                    var(name)
                        .with_context(|| format!("{name} must be set with SHARELY_APNS_KEY_FILE"))
                };
                Some(ApnsConfig {
                    key_pem,
                    key_id: required("SHARELY_APNS_KEY_ID")?,
                    team_id: required("SHARELY_APNS_TEAM_ID")?,
                    topic: required("SHARELY_APNS_TOPIC")?,
                    endpoint: if var("SHARELY_APNS_SANDBOX").as_deref() == Some("1") {
                        APNS_SANDBOX_ENDPOINT.into()
                    } else {
                        APNS_ENDPOINT.into()
                    },
                })
            }
            None => None,
        };
        Ok(Self { fcm, apns })
    }

    pub fn is_empty(&self) -> bool {
        self.fcm.is_none() && self.apns.is_none()
    }
}

/// Delivers queued notifications over HTTPS. Access tokens are cached and
/// renewed before they expire.
pub struct HttpPushSender {
    fcm: Option<(FcmConfig, rsa::pkcs1v15::SigningKey<rsa::sha2::Sha256>)>,
    apns: Option<(ApnsConfig, p256::ecdsa::SigningKey)>,
    client: reqwest::Client,
    /// APNs requires HTTP/2.
    apns_client: reqwest::Client,
    fcm_token: Arc<Mutex<Option<(String, Instant)>>>,
    apns_token: Arc<Mutex<Option<(String, Instant)>>>,
}

impl HttpPushSender {
    pub fn new(config: PushConfig) -> Result<Self> {
        let fcm = match config.fcm {
            Some(fcm) => {
                use rsa::pkcs8::DecodePrivateKey;
                let key = rsa::RsaPrivateKey::from_pkcs8_pem(&fcm.private_key_pem)
                    .context("the FCM service-account key is not a PKCS#8 RSA key")?;
                Some((fcm, rsa::pkcs1v15::SigningKey::new(key)))
            }
            None => None,
        };
        let apns = match config.apns {
            Some(apns) => {
                use p256::pkcs8::DecodePrivateKey;
                let key = p256::ecdsa::SigningKey::from_pkcs8_pem(&apns.key_pem)
                    .context("the APNs key is not a PKCS#8 P-256 key")?;
                Some((apns, key))
            }
            None => None,
        };
        if fcm.is_none() && apns.is_none() {
            bail!("no push provider is configured");
        }
        // ring, as in `sharely-net`: aws-lc-rs is not built anywhere in the
        // workspace. rustls deprecates ring's provider only for its lack of
        // post-quantum key exchange; pushes carry no content.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = || {
            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            rustls::ClientConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()
                .map(|builder| builder.with_root_certificates(roots).with_no_client_auth())
        };
        let mut apns_tls = tls().context("TLS setup")?;
        apns_tls.alpn_protocols = vec![b"h2".to_vec()];
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured(tls().context("TLS setup")?)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .context("HTTP client")?;
        let apns_client = reqwest::Client::builder()
            .tls_backend_preconfigured(apns_tls)
            .http2_prior_knowledge()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .context("HTTP/2 client")?;
        Ok(Self {
            fcm,
            apns,
            client,
            apns_client,
            fcm_token: Arc::default(),
            apns_token: Arc::default(),
        })
    }

    async fn send_fcm(&self, token: &str, payload: &Value) -> Result<(), PushError> {
        let Some((config, key)) = &self.fcm else {
            return Err(PushError::Temporary("FCM is not configured".into()));
        };
        let access = self.fcm_access_token(config, key).await?;
        // High priority wakes a sleeping phone at once, and Google lowers it for apps
        // that use it without showing the user anything: only for what it shows.
        let priority = match payload["kind"].as_str() {
            Some("mailbox_share" | "signal" | "chat") => "high",
            _ => "normal",
        };
        // FCM data values must be strings.
        let data: serde_json::Map<String, Value> = payload
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, value)| {
                let text = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                (name.clone(), Value::String(text))
            })
            .collect();
        let response = self
            .client
            .post(format!(
                "{}/v1/projects/{}/messages:send",
                config.endpoint, config.project_id
            ))
            .bearer_auth(access)
            .json(&json!({
                "message": {
                    "token": token,
                    "data": data,
                    "android": { "priority": priority },
                }
            }))
            .send()
            .await
            .map_err(|error| PushError::Temporary(format!("FCM: {error}")))?;
        let status = response.status().as_u16();
        if status == 200 {
            return Ok(());
        }
        let body = response.text().await.unwrap_or_default();
        match status {
            // UNREGISTERED: the app was uninstalled or the token rotated.
            404 => Err(PushError::InvalidToken),
            400 if body.contains("registration token") => Err(PushError::InvalidToken),
            401 => {
                *self.fcm_token.lock().expect("token cache") = None;
                Err(PushError::Temporary("FCM refused the access token".into()))
            }
            _ => Err(PushError::Temporary(format!("FCM answered {status}"))),
        }
    }

    async fn fcm_access_token(
        &self,
        config: &FcmConfig,
        key: &rsa::pkcs1v15::SigningKey<rsa::sha2::Sha256>,
    ) -> Result<String, PushError> {
        if let Some((token, until)) = self.fcm_token.lock().expect("token cache").clone()
            && Instant::now() < until
        {
            return Ok(token);
        }
        let now = unix_now();
        let header = json!({ "alg": "RS256", "typ": "JWT" });
        let claims = json!({
            "iss": config.client_email,
            "scope": FCM_SCOPE,
            "aud": config.token_uri,
            "iat": now,
            "exp": now + 3600,
        });
        let signing_input = jwt_signing_input(&header, &claims);
        let signature = {
            use rsa::signature::{SignatureEncoding, Signer};
            key.sign(signing_input.as_bytes()).to_vec()
        };
        let assertion = format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(signature));
        let response = self
            .client
            .post(&config.token_uri)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!(
                "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={assertion}"
            ))
            .send()
            .await
            .map_err(|error| PushError::Temporary(format!("FCM sign-in: {error}")))?;
        if !response.status().is_success() {
            return Err(PushError::Temporary(format!(
                "FCM sign-in answered {}",
                response.status().as_u16()
            )));
        }
        #[derive(Deserialize)]
        struct Issued {
            access_token: String,
            expires_in: u64,
        }
        let issued: Issued = response
            .json()
            .await
            .map_err(|error| PushError::Temporary(format!("FCM sign-in: {error}")))?;
        // Renewed a minute early.
        let until = Instant::now() + Duration::from_secs(issued.expires_in.saturating_sub(60));
        *self.fcm_token.lock().expect("token cache") = Some((issued.access_token.clone(), until));
        Ok(issued.access_token)
    }

    async fn send_apns(&self, token: &str, payload: &Value) -> Result<(), PushError> {
        let Some((config, key)) = &self.apns else {
            return Err(PushError::Temporary("APNs is not configured".into()));
        };
        // Device tokens are hex; anything else cannot be one and must not reach the URL.
        if token.is_empty() || token.len() > 200 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(PushError::InvalidToken);
        }
        let provider_token = self.apns_provider_token(config, key);
        let mut body = json!({ "aps": { "content-available": 1 } });
        if let (Some(body), Some(payload)) = (body.as_object_mut(), payload.as_object()) {
            for (name, value) in payload {
                if name != "aps" {
                    body.insert(name.clone(), value.clone());
                }
            }
        }
        let response = self
            .apns_client
            .post(format!("{}/3/device/{token}", config.endpoint))
            .header("authorization", format!("bearer {provider_token}"))
            .header("apns-topic", &config.topic)
            .header("apns-push-type", "background")
            .header("apns-priority", "5")
            .json(&body)
            .send()
            .await
            .map_err(|error| PushError::Temporary(format!("APNs: {error}")))?;
        let status = response.status().as_u16();
        if status == 200 {
            return Ok(());
        }
        let reason = response
            .json::<Value>()
            .await
            .ok()
            .and_then(|body| body.get("reason")?.as_str().map(str::to_owned))
            .unwrap_or_default();
        match (status, reason.as_str()) {
            // Unregistered: the app was removed or the token is no longer valid.
            (410, _) | (400, "BadDeviceToken" | "DeviceTokenNotForTopic") => {
                Err(PushError::InvalidToken)
            }
            (403, "ExpiredProviderToken" | "InvalidProviderToken") => {
                *self.apns_token.lock().expect("token cache") = None;
                Err(PushError::Temporary(format!(
                    "APNs refused the provider token: {reason}"
                )))
            }
            _ => Err(PushError::Temporary(format!(
                "APNs answered {status} {reason}"
            ))),
        }
    }

    fn apns_provider_token(&self, config: &ApnsConfig, key: &p256::ecdsa::SigningKey) -> String {
        let mut cached = self.apns_token.lock().expect("token cache");
        if let Some((token, until)) = cached.as_ref()
            && Instant::now() < *until
        {
            return token.clone();
        }
        let header = json!({ "alg": "ES256", "kid": config.key_id });
        let claims = json!({ "iss": config.team_id, "iat": unix_now() });
        let signing_input = jwt_signing_input(&header, &claims);
        let signature: p256::ecdsa::Signature = {
            use p256::ecdsa::signature::Signer;
            key.sign(signing_input.as_bytes())
        };
        let token = format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(signature.to_bytes())
        );
        *cached = Some((token.clone(), Instant::now() + APNS_TOKEN_LIFETIME));
        token
    }
}

impl PushSender for HttpPushSender {
    async fn send(&self, platform: &str, token: &str, payload: &Value) -> Result<(), PushError> {
        match platform {
            "fcm" => self.send_fcm(token, payload).await,
            "apns" => self.send_apns(token, payload).await,
            other => Err(PushError::Temporary(format!(
                "unknown push platform {other}"
            ))),
        }
    }
}

fn jwt_signing_input(header: &Value, claims: &Value) -> String {
    format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    )
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}
