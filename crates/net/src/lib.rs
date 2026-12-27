//! The client side of the server's HTTP API.
//!
//! `ServerClient` is blocking, so the UniFFI facade and the CLI can call it without
//! a runtime. It holds the device's bearer token in memory only and signs in again
//! when the token is missing, close to expiry, or refused.
//!
//! The server is blind and untrusted: everything it returns that matters (device
//! chains) is verified here or by the caller before use.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crypto::chain::{DeviceSet, verify_chain};
use crypto::keys::{DeviceKeys, SignContext, account_deletion_message, auth_message};
use proto::{ChainEntry, DeviceId, Entitlement, ShareHeader, ShareId};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use thiserror::Error;

/// Sign in again when the token has less than this left.
const TOKEN_REFRESH_MARGIN: Duration = Duration::from_secs(60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// The server's limit on chunk URLs in one request.
const MAX_URLS_PER_REQUEST: usize = 1024;
/// Large enough for the biggest mailbox chunk the server accepts (16 MiB).
const MAX_RESPONSE_BYTES: u64 = 17 * 1024 * 1024;
/// The server's cap on an opt-in crash report, including JSON overhead.
pub const MAX_CRASH_REPORT_BYTES: usize = 16 * 1024;

#[derive(Debug, Error)]
pub enum NetError {
    /// The server URL is unusable.
    #[error("invalid server URL: {0}")]
    InvalidUrl(&'static str),
    /// The request did not get an HTTP response.
    #[error("could not reach the server: {0}")]
    Transport(String),
    /// The server answered with an error status.
    #[error("server refused the request ({status}): {message}")]
    Api { status: u16, message: String },
    /// The server's answer was not what the API promises.
    #[error("unexpected server response: {0}")]
    Protocol(String),
}

impl NetError {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Api { status, .. } => Some(*status),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, NetError>;

struct Session {
    token: String,
    expires_at: Instant,
}

pub struct ServerClient {
    base: String,
    agent: ureq::Agent,
    session: Mutex<Option<Session>>,
}

impl std::fmt::Debug for ServerClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerClient")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

/// Checks a server URL and returns it without a trailing slash. Plain `http` is
/// accepted only for a loopback host, for development and tests.
pub fn normalize_base_url(url: &str) -> Result<String> {
    let url = url.trim().trim_end_matches('/');
    let (scheme, rest) = url
        .split_once("://")
        .ok_or(NetError::InvalidUrl("expected https://host"))?;
    if rest.is_empty() || rest.contains(['?', '#', '@', ' ']) {
        return Err(NetError::InvalidUrl("expected https://host"));
    }
    let authority = rest.split('/').next().unwrap_or_default();
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host)
    };
    if host.is_empty() {
        return Err(NetError::InvalidUrl("missing host"));
    }
    match scheme {
        "https" => Ok(url.to_owned()),
        "http" if matches!(host, "localhost" | "127.0.0.1" | "::1") => Ok(url.to_owned()),
        "http" => Err(NetError::InvalidUrl(
            "plain http is allowed only for localhost",
        )),
        _ => Err(NetError::InvalidUrl("expected https://host")),
    }
}

impl ServerClient {
    pub fn new(base_url: &str) -> Result<Self> {
        let base = normalize_base_url(base_url)?;
        // ring, not ureq's default aws-lc-rs, which fails to link for iOS. rustls
        // deprecates ring's provider only because it has no post-quantum key
        // exchange; file contents are end-to-end encrypted regardless, so this
        // affects only the TLS session to the server. Revisit when aws-lc-rs
        // builds for every app target.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(std::sync::Arc::new(provider))
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .into();
        Ok(Self {
            base,
            agent,
            session: Mutex::new(None),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// `POST /v1/accounts`. Returns the account's user id.
    pub fn create_account(&self, chain: &[ChainEntry]) -> Result<[u8; 32]> {
        let record: AccountRecord =
            self.request("POST", "/v1/accounts", None, Some(chain_body(chain)?))?;
        unhex_array(&record.user_id)
            .ok_or_else(|| NetError::Protocol("account record has no user id".into()))
    }

    /// `GET /v1/accounts/{user_id}/chain`. The chain is verified and must hash to
    /// `user_id`, so the server cannot substitute another account's devices.
    pub fn fetch_chain(&self, user_id: &[u8; 32]) -> Result<(Vec<ChainEntry>, DeviceSet)> {
        let body: ChainBody = self.request(
            "GET",
            &format!("/v1/accounts/{}/chain", hex(user_id)),
            None,
            None,
        )?;
        let chain = body
            .chain
            .iter()
            .map(|entry| unhex(entry).and_then(|bytes| proto::decode::<ChainEntry>(&bytes).ok()))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| NetError::Protocol("malformed chain entry".into()))?;
        let set = verify_chain(&chain).map_err(|error| {
            NetError::Protocol(format!("server sent an invalid chain: {error}"))
        })?;
        if &set.user_id != user_id {
            return Err(NetError::Protocol(
                "server sent another account's chain".into(),
            ));
        }
        Ok((chain, set))
    }

    /// `PUT /v1/accounts/{user_id}/chain` with the full, extended chain.
    pub fn update_chain(&self, user_id: &[u8; 32], chain: &[ChainEntry]) -> Result<()> {
        let _: AccountRecord = self.request(
            "PUT",
            &format!("/v1/accounts/{}/chain", hex(user_id)),
            None,
            Some(chain_body(chain)?),
        )?;
        Ok(())
    }

    /// Challenge-response login. Replaces any token held.
    pub fn sign_in(&self, keys: &DeviceKeys) -> Result<()> {
        self.new_session(keys).map(|_| ())
    }

    /// Whether a token that has not expired is held.
    pub fn is_signed_in(&self) -> bool {
        self.session
            .lock()
            .ok()
            .and_then(|session| session.as_ref().map(|s| s.expires_at > Instant::now()))
            .unwrap_or(false)
    }

    /// Forget the token. The server expires it on its own.
    pub fn sign_out(&self) {
        if let Ok(mut session) = self.session.lock() {
            *session = None;
        }
    }

    /// What the account uses of its plan's server allowances (`/v1/usage`).
    pub fn usage(&self, keys: &DeviceKeys) -> Result<Usage> {
        self.authorized(keys, "GET", "/v1/usage", None)
    }

    /// `GET /billing/entitlement` for the signed-in device's account.
    pub fn entitlement(&self, keys: &DeviceKeys) -> Result<Entitlement> {
        let record: EntitlementRecord =
            self.authorized(keys, "GET", "/billing/entitlement", None)?;
        record.into_entitlement()
    }

    /// `GET /billing/purchase-options`: the providers the server takes, their
    /// product ids, and the account identifiers to pass to Play Billing
    /// (`obfuscatedAccountId`) and StoreKit (`appAccountToken`).
    pub fn purchase_options(&self, keys: &DeviceKeys) -> Result<PurchaseOptions> {
        self.authorized(keys, "GET", "/billing/purchase-options", None)
    }

    /// `POST /billing/purchases`: hand a store purchase to the server, which
    /// verifies it with the store. `provider` is `play` (a purchase token) or
    /// `storekit` (a transaction's JWS representation). Returns the account's
    /// entitlement afterwards.
    pub fn submit_purchase(
        &self,
        keys: &DeviceKeys,
        provider: &str,
        token: &str,
    ) -> Result<Entitlement> {
        let record: EntitlementRecord = self.authorized(
            keys,
            "POST",
            "/billing/purchases",
            Some(serde_json::json!({ "provider": provider, "token": token })),
        )?;
        record.into_entitlement()
    }

    /// `POST /billing/checkout-session`: a Stripe Checkout page for the paid
    /// plan, to open in the browser.
    pub fn checkout_url(&self, keys: &DeviceKeys) -> Result<String> {
        let record: UrlRecord = self.authorized(keys, "POST", "/billing/checkout-session", None)?;
        Ok(record.url)
    }

    /// `POST /billing/portal-session`: the Stripe Customer Portal, where a
    /// customer who paid by card changes their card or cancels.
    pub fn billing_portal_url(&self, keys: &DeviceKeys) -> Result<String> {
        let record: UrlRecord = self.authorized(keys, "POST", "/billing/portal-session", None)?;
        Ok(record.url)
    }

    /// A JSON request as the signed-in device. Signs in first when needed, and once
    /// more if the server no longer accepts the token (expired early or revoked
    /// server-side).
    pub fn authorized<T: DeserializeOwned>(
        &self,
        keys: &DeviceKeys,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<T> {
        let token = self.token(keys)?;
        match self.request(method, path, Some(&token), body.clone()) {
            Err(error) if error.status() == Some(401) => {
                let token = self.new_session(keys)?;
                self.request(method, path, Some(&token), body)
            }
            other => other,
        }
    }

    /// A JSON request that needs no sign-in.
    pub fn anonymous<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<T> {
        self.request(method, path, None, body)
    }

    /// A JSON request with a token that is not this device's, such as that of a place
    /// nearby or of a link made without an account.
    pub fn with_token<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<T> {
        self.request(method, path, Some(token), body)
    }

    /// Upload bytes with such a token.
    pub fn put_with_token(&self, path: &str, token: &str, bytes: &[u8]) -> Result<()> {
        self.exchange("PUT", path, Some(token), Body::Bytes(bytes))
            .map(|_| ())
    }

    fn token(&self, keys: &DeviceKeys) -> Result<String> {
        let held = self
            .session
            .lock()
            .map_err(|_| NetError::Protocol("session state is unavailable".into()))?
            .as_ref()
            .filter(|session| session.expires_at > Instant::now() + TOKEN_REFRESH_MARGIN)
            .map(|session| session.token.clone());
        match held {
            Some(token) => Ok(token),
            None => self.new_session(keys),
        }
    }

    fn new_session(&self, keys: &DeviceKeys) -> Result<String> {
        let device_id = keys.public().device_id();
        let challenge: ChallengeRecord = self.request(
            "POST",
            "/v1/auth/challenge",
            None,
            Some(json!({ "device_id": hex(&device_id) })),
        )?;
        let nonce = unhex(&challenge.nonce)
            .filter(|nonce| nonce.len() == 32)
            .ok_or_else(|| NetError::Protocol("malformed challenge".into()))?;
        let signature = keys.sign(
            SignContext::AuthChallenge,
            &auth_message(&nonce, &device_id),
        );
        let started = Instant::now();
        let record: TokenRecord = self.request(
            "POST",
            "/v1/auth/token",
            None,
            Some(json!({
                "device_id": hex(&device_id),
                "nonce": challenge.nonce,
                "signature": hex(&signature),
            })),
        )?;
        if unhex(&record.token).is_none_or(|token| token.len() != 32) {
            return Err(NetError::Protocol("malformed token".into()));
        }
        let lifetime = Duration::from_secs(u64::try_from(record.expires_in).unwrap_or(0));
        let mut session = self
            .session
            .lock()
            .map_err(|_| NetError::Protocol("session state is unavailable".into()))?;
        *session = Some(Session {
            token: record.token.clone(),
            expires_at: started + lifetime,
        });
        Ok(record.token)
    }

    fn request<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Result<T> {
        let body = match &body {
            Some(value) => Body::Json(value),
            None => Body::None,
        };
        let bytes = self.exchange(method, path, token, body)?;
        let text = if bytes.is_empty() {
            b"null".as_slice()
        } else {
            &bytes
        };
        serde_json::from_slice(text)
            .map_err(|error| NetError::Protocol(format!("{method} {path}: {error}")))
    }

    /// One HTTP exchange. Returns the response body of a 2xx answer.
    fn exchange(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Body,
    ) -> Result<Vec<u8>> {
        self.exchange_reply(method, path, token, body)
            .map(|reply| reply.body)
    }

    /// `exchange`, keeping the status and the clipboard sequence header.
    fn exchange_reply(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Body,
    ) -> Result<Reply> {
        let url = format!("{}{path}", self.base);
        let transport = |error: ureq::Error| NetError::Transport(error.to_string());
        let bearer = token.map(|token| format!("Bearer {token}"));
        let mut response = match (method, body) {
            ("GET" | "DELETE", Body::None) => {
                let mut request = if method == "GET" {
                    self.agent.get(&url)
                } else {
                    self.agent.delete(&url)
                };
                if let Some(bearer) = &bearer {
                    request = request.header("authorization", bearer);
                }
                request.call().map_err(transport)?
            }
            ("POST" | "PUT" | "PATCH", body) => {
                let mut request = match method {
                    "POST" => self.agent.post(&url),
                    "PUT" => self.agent.put(&url),
                    _ => self.agent.patch(&url),
                };
                if let Some(bearer) = &bearer {
                    request = request.header("authorization", bearer);
                }
                match body {
                    Body::Json(value) => request.send_json(value).map_err(transport)?,
                    Body::Bytes(bytes) => request
                        .content_type("application/octet-stream")
                        .send(bytes)
                        .map_err(transport)?,
                    Body::None => request.send_empty().map_err(transport)?,
                }
            }
            _ => return Err(NetError::Protocol("unsupported request".into())),
        };
        let status = response.status().as_u16();
        let clipboard_seq = response
            .headers()
            .get(CLIPBOARD_SEQ_HEADER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES)
            .read_to_vec()
            .map_err(|error| NetError::Transport(error.to_string()))?;
        if !(200..300).contains(&status) {
            let message = serde_json::from_slice::<Value>(&bytes)
                .ok()
                .and_then(|value| value.get("error")?.as_str().map(str::to_owned))
                .unwrap_or_else(|| "no detail".into());
            return Err(NetError::Api { status, message });
        }
        Ok(Reply {
            status,
            clipboard_seq,
            body: bytes,
        })
    }

    /// `exchange` as the signed-in device, signing in again once on a 401.
    fn authorized_exchange(
        &self,
        keys: &DeviceKeys,
        method: &str,
        path: &str,
        body: Body,
    ) -> Result<Vec<u8>> {
        self.authorized_reply(keys, method, path, body)
            .map(|reply| reply.body)
    }

    fn authorized_reply(
        &self,
        keys: &DeviceKeys,
        method: &str,
        path: &str,
        body: Body,
    ) -> Result<Reply> {
        let token = self.token(keys)?;
        match self.exchange_reply(method, path, Some(&token), body) {
            Err(error) if error.status() == Some(401) => {
                let token = self.new_session(keys)?;
                self.exchange_reply(method, path, Some(&token), body)
            }
            other => other,
        }
    }

    /// `POST /v1/accounts/{user_id}/delete`: delete the account and all it stored on
    /// the server. The device confirms with a signature over a fresh challenge.
    pub fn delete_account(&self, keys: &DeviceKeys, user_id: &[u8; 32]) -> Result<()> {
        let path = format!("/v1/accounts/{}/delete", hex(user_id));
        let confirm = || -> Result<Value> {
            let challenge: ChallengeRecord = self.request(
                "POST",
                "/v1/auth/challenge",
                None,
                Some(json!({ "device_id": hex(&keys.public().device_id()) })),
            )?;
            let nonce = unhex(&challenge.nonce)
                .filter(|nonce| nonce.len() == 32)
                .ok_or_else(|| NetError::Protocol("malformed challenge".into()))?;
            let signature = keys.sign(
                SignContext::AccountDeletion,
                &account_deletion_message(user_id, &nonce),
            );
            Ok(json!({ "nonce": challenge.nonce, "signature": hex(&signature) }))
        };
        let body = confirm()?;
        let token = self.token(keys)?;
        match self.exchange("POST", &path, Some(&token), Body::Json(&body)) {
            Err(error) if error.status() == Some(401) => {
                // The token or the challenge expired: both are fresh this time.
                let token = self.new_session(keys)?;
                let body = confirm()?;
                self.exchange("POST", &path, Some(&token), Body::Json(&body))?;
            }
            other => {
                other?;
            }
        }
        self.sign_out();
        Ok(())
    }

    // --- Push ---------------------------------------------------------------------

    /// `PUT /v1/push/registration`: this device's push token, replacing any earlier
    /// one. `platform` is "apns" or "fcm". Pushes carry no content, only a wake-up.
    pub fn register_push(&self, keys: &DeviceKeys, platform: &str, token: &str) -> Result<()> {
        let _: Value = self.authorized(
            keys,
            "PUT",
            "/v1/push/registration",
            Some(json!({ "platform": platform, "token": token })),
        )?;
        Ok(())
    }

    /// `DELETE /v1/push/registration`: stop waking this device.
    pub fn unregister_push(&self, keys: &DeviceKeys) -> Result<()> {
        self.authorized_exchange(keys, "DELETE", "/v1/push/registration", Body::None)
            .map(|_| ())
    }

    /// `POST /v1/crash-reports`: an opt-in report about an uncaught exception.
    /// The caller decides whether to report; this only sends what the server
    /// accepts, as the signed-in device, and never keeps a copy.
    pub fn submit_crash_report(
        &self,
        keys: &DeviceKeys,
        app: &str,
        version: &str,
        message: &str,
        stack: &str,
        occurred_at: i64,
    ) -> Result<()> {
        let body = crash_report_body(app, version, message, stack, occurred_at)?;
        let _: Value = self.authorized(keys, "POST", "/v1/crash-reports", Some(body))?;
        Ok(())
    }

    // --- Kept files ----------------------------------------------------------------

    /// `PUT /v1/files/{id}`: start a file the account keeps on the server, of
    /// `chunk_count` chunks and `size_bytes` of ciphertext in all. Repeating it for
    /// the same file is accepted, to resume an upload.
    pub fn create_kept_file(
        &self,
        keys: &DeviceKeys,
        file_id: &[u8; 16],
        chunk_count: u32,
        size_bytes: u64,
    ) -> Result<()> {
        let _: Value = self.authorized(
            keys,
            "PUT",
            &format!("/v1/files/{}", hex(file_id)),
            Some(json!({ "chunk_count": chunk_count, "size_bytes": size_bytes })),
        )?;
        Ok(())
    }

    // --- Presence and signals ----------------------------------------------------

    /// `PUT /v1/presence/{device_id}`: tell other devices how to reach this one for
    /// `ttl_seconds` (30 to 3600): a relay URL and up to 16 direct addresses.
    pub fn put_presence(
        &self,
        keys: &DeviceKeys,
        relay_url: Option<&str>,
        endpoints: &[String],
        ttl_seconds: u32,
    ) -> Result<()> {
        let path = format!("/v1/presence/{}", hex(&keys.public().device_id()));
        let _: Value = self.authorized(
            keys,
            "PUT",
            &path,
            Some(json!({
                "relay_url": relay_url,
                "endpoints": endpoints,
                "ttl_seconds": ttl_seconds,
            })),
        )?;
        Ok(())
    }

    /// `PUT /v1/files/{id}/chunks/{index}`: one ciphertext chunk.
    pub fn upload_kept_chunk(
        &self,
        keys: &DeviceKeys,
        file_id: &[u8; 16],
        index: u32,
        ciphertext: &[u8],
    ) -> Result<()> {
        self.authorized_exchange(
            keys,
            "PUT",
            &format!("/v1/files/{}/chunks/{index}", hex(file_id)),
            Body::Bytes(ciphertext),
        )
        .map(|_| ())
    }

    /// `POST /v1/files/{id}/complete`: every chunk is uploaded.
    pub fn complete_kept_file(&self, keys: &DeviceKeys, file_id: &[u8; 16]) -> Result<()> {
        self.authorized_exchange(
            keys,
            "POST",
            &format!("/v1/files/{}/complete", hex(file_id)),
            Body::None,
        )
        .map(|_| ())
    }

    /// `GET /v1/files/{id}/chunks/{index}`: one ciphertext chunk of a complete file.
    pub fn download_kept_chunk(
        &self,
        keys: &DeviceKeys,
        file_id: &[u8; 16],
        index: u32,
    ) -> Result<Vec<u8>> {
        self.authorized_exchange(
            keys,
            "GET",
            &format!("/v1/files/{}/chunks/{index}", hex(file_id)),
            Body::None,
        )
    }

    /// `DELETE /v1/files/{id}`. False if the server did not have it.
    pub fn delete_kept_file(&self, keys: &DeviceKeys, file_id: &[u8; 16]) -> Result<bool> {
        match self.authorized_exchange(
            keys,
            "DELETE",
            &format!("/v1/files/{}", hex(file_id)),
            Body::None,
        ) {
            Ok(_) => Ok(true),
            Err(error) if error.status() == Some(404) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// `GET /v1/presence/{device_id}`: how to reach a device, if it has published
    /// its presence and it has not expired.
    pub fn get_presence(
        &self,
        keys: &DeviceKeys,
        device_id: &DeviceId,
    ) -> Result<Option<Presence>> {
        let path = format!("/v1/presence/{}", hex(device_id));
        match self.authorized::<PresenceBody>(keys, "GET", &path, None) {
            Ok(body) => Ok(Some(Presence {
                relay_url: body.relay_url,
                endpoints: body.endpoints,
            })),
            Err(error) if error.status() == Some(404) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// `GET /v1/files`: the account's kept files and its quota.
    pub fn list_kept_files(&self, keys: &DeviceKeys) -> Result<KeptFiles> {
        let body: KeptFilesBody = self.authorized(keys, "GET", "/v1/files", None)?;
        let files = body
            .files
            .into_iter()
            .map(|file| {
                Ok(KeptFile {
                    file_id: unhex_array(&file.file_id)
                        .ok_or_else(|| NetError::Protocol("malformed file id".into()))?,
                    size_bytes: file.size_bytes,
                    complete: file.complete,
                    created_at: file.created_at,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(KeptFiles {
            files,
            used_bytes: body.used_bytes,
            quota_bytes: body.quota_bytes,
        })
    }

    /// `DELETE /v1/presence/{device_id}`: stop advertising this device.
    pub fn delete_presence(&self, keys: &DeviceKeys) -> Result<()> {
        let path = format!("/v1/presence/{}", hex(&keys.public().device_id()));
        self.authorized_exchange(keys, "DELETE", &path, Body::None)
            .map(|_| ())
    }

    /// `POST /v1/signals/{device_id}`: queue a signal for a device for up to a day.
    /// `signed` is the signal encoded and signed by `sharely_core::signal`.
    pub fn send_signal(
        &self,
        keys: &DeviceKeys,
        recipient: &DeviceId,
        kind: &str,
        signed: &[u8],
    ) -> Result<()> {
        let path = format!("/v1/signals/{}", hex(recipient));
        let _: Value = self.authorized(
            keys,
            "POST",
            &path,
            Some(json!({ "kind": kind, "payload": { "signed": hex(signed) } })),
        )?;
        Ok(())
    }

    /// `GET /v1/signals/{device_id}`: up to 100 signals queued for this device,
    /// oldest first. A signal whose payload is not a signed signal has an empty
    /// `signed`, which the caller drops.
    pub fn list_signals(&self, keys: &DeviceKeys) -> Result<Vec<QueuedSignal>> {
        let path = format!("/v1/signals/{}", hex(&keys.public().device_id()));
        let records: Vec<SignalBody> = self.authorized(keys, "GET", &path, None)?;
        records
            .into_iter()
            .map(|record| {
                let sender = unhex_array(&record.sender_device_id)
                    .ok_or_else(|| NetError::Protocol("malformed signal sender".into()))?;
                let signed = record
                    .payload
                    .get("signed")
                    .and_then(Value::as_str)
                    .and_then(unhex)
                    .unwrap_or_default();
                Ok(QueuedSignal {
                    signal_id: record.signal_id,
                    sender,
                    kind: record.kind,
                    signed,
                })
            })
            .collect()
    }

    /// `DELETE /v1/signals/{device_id}/{signal_id}`: remove a signal once handled.
    /// A signal already removed is not an error.
    pub fn acknowledge_signal(&self, keys: &DeviceKeys, signal_id: i64) -> Result<()> {
        let path = format!(
            "/v1/signals/{}/{signal_id}",
            hex(&keys.public().device_id())
        );
        match self.authorized_exchange(keys, "DELETE", &path, Body::None) {
            Err(error) if error.status() == Some(404) => Ok(()),
            other => other.map(|_| ()),
        }
    }

    // --- Mailbox (ADR 0010) ------------------------------------------------------

    /// `PUT /v1/mailbox/shares/{id}` with a header sealed to its recipients and
    /// signed by this device. `size_bytes` is the total ciphertext to upload.
    pub fn create_mailbox_share(
        &self,
        keys: &DeviceKeys,
        header: &ShareHeader,
        size_bytes: u64,
    ) -> Result<()> {
        let encoded = proto::encode(header)
            .map_err(|_| NetError::Protocol("header could not be encoded".into()))?;
        let _: Value = self.authorized(
            keys,
            "PUT",
            &format!("/v1/mailbox/shares/{}", hex(&header.id)),
            Some(json!({ "header": hex(&encoded), "size_bytes": size_bytes })),
        )?;
        Ok(())
    }

    /// `PUT /v1/mailbox/shares/{id}/chunks/{index}`: one ciphertext chunk.
    pub fn upload_mailbox_chunk(
        &self,
        keys: &DeviceKeys,
        share_id: &ShareId,
        index: u32,
        ciphertext: &[u8],
    ) -> Result<()> {
        self.authorized_exchange(
            keys,
            "PUT",
            &format!("/v1/mailbox/shares/{}/chunks/{index}", hex(share_id)),
            Body::Bytes(ciphertext),
        )
        .map(|_| ())
    }

    /// `POST /v1/mailbox/shares/{id}/complete`: every chunk is uploaded; the
    /// recipients may now see the share.
    pub fn complete_mailbox_share(&self, keys: &DeviceKeys, share_id: &ShareId) -> Result<()> {
        self.authorized_exchange(
            keys,
            "POST",
            &format!("/v1/mailbox/shares/{}/complete", hex(share_id)),
            Body::None,
        )
        .map(|_| ())
    }

    /// `DELETE /v1/mailbox/shares/{id}`: the owner withdraws a share.
    pub fn delete_mailbox_share(&self, keys: &DeviceKeys, share_id: &ShareId) -> Result<()> {
        self.authorized_exchange(
            keys,
            "DELETE",
            &format!("/v1/mailbox/shares/{}", hex(share_id)),
            Body::None,
        )
        .map(|_| ())
    }

    /// `POST /v1/mailbox/shares/{id}/chunk-urls`: absolute URLs that upload
    /// (`upload` true; owner only) or download chunks without a token, for a
    /// platform background-transfer service. Returns when they expire (Unix
    /// seconds; 15 minutes from now) and one `(index, url)` per chunk asked for.
    pub fn mailbox_chunk_urls(
        &self,
        keys: &DeviceKeys,
        share_id: &ShareId,
        upload: bool,
        chunks: &[u32],
    ) -> Result<(i64, Vec<(u32, String)>)> {
        let mut expires_at = i64::MAX;
        let mut urls = Vec::with_capacity(chunks.len());
        for batch in chunks.chunks(MAX_URLS_PER_REQUEST) {
            let record: ChunkUrlsRecord = self.authorized(
                keys,
                "POST",
                &format!("/v1/mailbox/shares/{}/chunk-urls", hex(share_id)),
                Some(json!({
                    "method": if upload { "put" } else { "get" },
                    "chunks": batch,
                })),
            )?;
            if record.urls.len() != batch.len()
                || record
                    .urls
                    .iter()
                    .zip(batch)
                    .any(|(url, index)| url.index != *index || !url.url.starts_with('/'))
            {
                return Err(NetError::Protocol(
                    "server sent the wrong chunk URLs".into(),
                ));
            }
            expires_at = expires_at.min(record.expires_at);
            urls.extend(
                record
                    .urls
                    .into_iter()
                    .map(|url| (url.index, format!("{}{}", self.base, url.url))),
            );
        }
        Ok((expires_at, urls))
    }

    /// Upload a chunk to a signed URL from `mailbox_chunk_urls`. Platforms upload
    /// through their own background service instead; this is for tests and the CLI.
    pub fn put_signed_url(&self, url: &str, ciphertext: &[u8]) -> Result<()> {
        self.exchange("PUT", self.signed_path(url)?, None, Body::Bytes(ciphertext))
            .map(|_| ())
    }

    /// Download a chunk from a signed URL from `mailbox_chunk_urls`.
    pub fn get_signed_url(&self, url: &str) -> Result<Vec<u8>> {
        self.exchange("GET", self.signed_path(url)?, None, Body::None)
    }

    /// A signed URL's path, refusing URLs for any other server.
    fn signed_path<'a>(&self, url: &'a str) -> Result<&'a str> {
        url.strip_prefix(self.base.as_str())
            .filter(|path| path.starts_with("/v1/mailbox/blobs/"))
            .ok_or_else(|| NetError::Protocol("not a signed URL for this server".into()))
    }

    /// `GET /v1/mailbox/inbox`: completed shares waiting for this device.
    pub fn mailbox_inbox(&self, keys: &DeviceKeys) -> Result<Vec<InboxEntry>> {
        let entries: Vec<InboxRecord> = self.authorized(keys, "GET", "/v1/mailbox/inbox", None)?;
        entries
            .into_iter()
            .map(|entry| {
                Ok(InboxEntry {
                    share_id: unhex_array(&entry.share_id)
                        .ok_or_else(|| NetError::Protocol("malformed inbox share id".into()))?,
                    sender_device: unhex_array(&entry.sender_device)
                        .ok_or_else(|| NetError::Protocol("malformed inbox sender".into()))?,
                    size_bytes: u64::try_from(entry.size_bytes)
                        .map_err(|_| NetError::Protocol("negative inbox size".into()))?,
                    chunk_count: u32::try_from(entry.chunk_count)
                        .map_err(|_| NetError::Protocol("negative inbox chunk count".into()))?,
                })
            })
            .collect()
    }

    /// `GET /v1/mailbox/shares/{id}`: the share's signed header. The caller must
    /// still verify its signature against a sender it knows.
    pub fn mailbox_header(&self, keys: &DeviceKeys, share_id: &ShareId) -> Result<ShareHeader> {
        let record: MailboxShareRecord = self.authorized(
            keys,
            "GET",
            &format!("/v1/mailbox/shares/{}", hex(share_id)),
            None,
        )?;
        let header: ShareHeader = unhex(&record.header)
            .and_then(|bytes| proto::decode(&bytes).ok())
            .ok_or_else(|| NetError::Protocol("malformed share header".into()))?;
        if &header.id != share_id {
            return Err(NetError::Protocol(
                "server sent another share's header".into(),
            ));
        }
        Ok(header)
    }

    /// `GET /v1/mailbox/shares/{id}/chunks/{index}`: one ciphertext chunk.
    pub fn download_mailbox_chunk(
        &self,
        keys: &DeviceKeys,
        share_id: &ShareId,
        index: u32,
    ) -> Result<Vec<u8>> {
        self.authorized_exchange(
            keys,
            "GET",
            &format!("/v1/mailbox/shares/{}/chunks/{index}", hex(share_id)),
            Body::None,
        )
    }

    /// `POST /v1/mailbox/shares/{id}/downloaded`. Returns how many recipients have
    /// not downloaded yet; at zero the server has deleted the share.
    pub fn mark_mailbox_downloaded(&self, keys: &DeviceKeys, share_id: &ShareId) -> Result<u64> {
        let record: DownloadedRecord = self.authorized(
            keys,
            "POST",
            &format!("/v1/mailbox/shares/{}/downloaded", hex(share_id)),
            None,
        )?;
        u64::try_from(record.remaining)
            .map_err(|_| NetError::Protocol("negative remaining count".into()))
    }

    // --- Share links -------------------------------------------------------------

    /// `POST /v1/links`: reserve a link id for a file of this layout.
    pub fn create_link(&self, keys: &DeviceKeys, request: &LinkRequest) -> Result<LinkInfo> {
        let record: LinkRecord = self.authorized(
            keys,
            "POST",
            "/v1/links",
            Some(json!({
                "size_bytes": request.size_bytes,
                "chunk_size": request.chunk_size,
                "chunk_count": request.chunk_count,
                "cipher": request.cipher,
                "expires_days": request.expires_days,
                "max_downloads": request.max_downloads,
            })),
        )?;
        record.into_info()
    }

    /// `PUT /v1/links/{id}/chunks/{index}`: one ciphertext chunk.
    pub fn upload_link_chunk(
        &self,
        keys: &DeviceKeys,
        link_id: &[u8; 16],
        index: u32,
        ciphertext: &[u8],
    ) -> Result<()> {
        self.authorized_exchange(
            keys,
            "PUT",
            &format!("/v1/links/{}/chunks/{index}", hex(link_id)),
            Body::Bytes(ciphertext),
        )
        .map(|_| ())
    }

    /// `POST /v1/links/{id}/complete`: every chunk is uploaded; the link goes live.
    pub fn complete_link(&self, keys: &DeviceKeys, link_id: &[u8; 16]) -> Result<LinkInfo> {
        let record: LinkRecord = self.authorized(
            keys,
            "POST",
            &format!("/v1/links/{}/complete", hex(link_id)),
            None,
        )?;
        record.into_info()
    }

    /// `GET /v1/links`: this account's unexpired links.
    pub fn list_links(&self, keys: &DeviceKeys) -> Result<Vec<LinkInfo>> {
        let records: Vec<LinkRecord> = self.authorized(keys, "GET", "/v1/links", None)?;
        records.into_iter().map(LinkRecord::into_info).collect()
    }

    /// `DELETE /v1/links/{id}`: revoke a link; its ciphertext goes with it.
    pub fn delete_link(&self, keys: &DeviceKeys, link_id: &[u8; 16]) -> Result<()> {
        self.authorized_exchange(
            keys,
            "DELETE",
            &format!("/v1/links/{}", hex(link_id)),
            Body::None,
        )
        .map(|_| ())
    }

    // --- Clipboard ----------------------------------------------------------------

    /// `POST /v1/clipboard`: an item sealed by `ShareEngine::seal_clip`. Returns
    /// its sequence.
    pub fn post_clipboard(&self, keys: &DeviceKeys, item: &[u8]) -> Result<u64> {
        let reply = self.authorized_exchange(keys, "POST", "/v1/clipboard", Body::Bytes(item))?;
        sequence(&reply)
    }

    /// `GET /v1/clipboard?after=&wait=`: the newest item for this device newer than
    /// `after`, as `(seq, item)`, waiting up to `wait_seconds` (at most
    /// `MAX_WAIT_SECONDS`) for one.
    pub fn poll_clipboard(
        &self,
        keys: &DeviceKeys,
        after: u64,
        wait_seconds: u64,
    ) -> Result<Option<(u64, Vec<u8>)>> {
        let reply = self.authorized_reply(
            keys,
            "GET",
            &format!(
                "/v1/clipboard?after={after}&wait={}",
                wait_seconds.min(MAX_WAIT_SECONDS)
            ),
            Body::None,
        )?;
        if reply.status == 204 {
            return Ok(None);
        }
        let seq = reply
            .clipboard_seq
            .and_then(|seq| seq.parse().ok())
            .ok_or_else(|| NetError::Protocol("clipboard item has no sequence".into()))?;
        Ok(Some((seq, reply.body)))
    }

    /// `DELETE /v1/clipboard`: drop the account's item from the server.
    pub fn clear_clipboard(&self, keys: &DeviceKeys) -> Result<()> {
        self.authorized_exchange(keys, "DELETE", "/v1/clipboard", Body::None)
            .map(|_| ())
    }

    // --- Synced documents ------------------------------------------------------------

    /// `POST /v1/sync/docs/{id}/ops`: an op queued by the engine. A snapshot passes
    /// the sequence it replaces. Returns the op's sequence.
    pub fn post_sync_op(
        &self,
        keys: &DeviceKeys,
        doc_id: &[u8; 16],
        item: &[u8],
        snapshot_through: Option<u64>,
    ) -> Result<u64> {
        let query =
            snapshot_through.map_or_else(String::new, |seq| format!("?snapshot_through={seq}"));
        let reply = self.authorized_exchange(
            keys,
            "POST",
            &format!("/v1/sync/docs/{}/ops{query}", hex(doc_id)),
            Body::Bytes(item),
        )?;
        sequence(&reply)
    }

    /// `GET /v1/sync/docs/{id}/ops?after=`: one page of ops in order, and whether
    /// more follow.
    pub fn sync_ops(&self, keys: &DeviceKeys, doc_id: &[u8; 16], after: u64) -> Result<OpPage> {
        #[derive(Deserialize)]
        struct Op {
            seq: i64,
            op: String,
        }
        #[derive(Deserialize)]
        struct Page {
            ops: Vec<Op>,
            more: bool,
        }
        let page: Page = self.authorized(
            keys,
            "GET",
            &format!("/v1/sync/docs/{}/ops?after={after}&limit=200", hex(doc_id)),
            None,
        )?;
        let ops = page
            .ops
            .into_iter()
            .map(|op| {
                let seq = u64::try_from(op.seq)
                    .map_err(|_| NetError::Protocol("negative op sequence".into()))?;
                let bytes = unhex(&op.op).ok_or_else(|| NetError::Protocol("invalid op".into()))?;
                Ok((seq, bytes))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((ops, page.more))
    }

    /// `GET /v1/sync/changes?after=&wait=`: documents with ops newer than `after`
    /// and the cursor to pass next, waiting up to `wait_seconds` (at most
    /// `MAX_WAIT_SECONDS`) when nothing changed.
    pub fn sync_changes(
        &self,
        keys: &DeviceKeys,
        after: u64,
        wait_seconds: u64,
    ) -> Result<(Vec<[u8; 16]>, u64)> {
        #[derive(Deserialize)]
        struct Doc {
            doc_id: String,
        }
        #[derive(Deserialize)]
        struct Changes {
            docs: Vec<Doc>,
            cursor: i64,
        }
        let changes: Changes = self.authorized(
            keys,
            "GET",
            &format!(
                "/v1/sync/changes?after={after}&wait={}",
                wait_seconds.min(MAX_WAIT_SECONDS)
            ),
            None,
        )?;
        let docs = changes
            .docs
            .iter()
            .map(|doc| {
                unhex_array(&doc.doc_id).ok_or_else(|| NetError::Protocol("invalid doc_id".into()))
            })
            .collect::<Result<Vec<_>>>()?;
        let cursor = u64::try_from(changes.cursor)
            .map_err(|_| NetError::Protocol("negative sync cursor".into()))?;
        Ok((docs, cursor))
    }

    /// `DELETE /v1/sync/docs/{id}`: free a deleted document's ops on the server.
    pub fn delete_sync_doc(&self, keys: &DeviceKeys, doc_id: &[u8; 16]) -> Result<()> {
        self.authorized_exchange(
            keys,
            "DELETE",
            &format!("/v1/sync/docs/{}", hex(doc_id)),
            Body::None,
        )
        .map(|_| ())
    }

    /// `GET /v1/public/links/{id}`: a live link's layout. No login needed.
    pub fn public_link(&self, link_id: &[u8; 16]) -> Result<PublicLink> {
        let record: PublicLinkRecord = self.request(
            "GET",
            &format!("/v1/public/links/{}", hex(link_id)),
            None,
            None,
        )?;
        let number = |value: i64, what: &str| {
            u32::try_from(value).map_err(|_| NetError::Protocol(format!("invalid link {what}")))
        };
        Ok(PublicLink {
            cipher: u16::try_from(record.cipher)
                .map_err(|_| NetError::Protocol("invalid link cipher".into()))?,
            chunk_size: number(record.chunk_size, "chunk size")?,
            chunk_count: number(record.chunk_count, "chunk count")?,
            size_bytes: u64::try_from(record.size_bytes)
                .map_err(|_| NetError::Protocol("invalid link size".into()))?,
        })
    }

    /// `GET /v1/public/links/{id}/chunks/{index}`. Fetching chunk 0 starts a
    /// download and counts against the link's download limit.
    pub fn public_link_chunk(&self, link_id: &[u8; 16], index: u32) -> Result<Vec<u8>> {
        self.exchange(
            "GET",
            &format!("/v1/public/links/{}/chunks/{index}", hex(link_id)),
            None,
            Body::None,
        )
    }
}

/// What `POST /v1/links` reserves.
/// A file the account keeps on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptFile {
    pub file_id: [u8; 16],
    pub size_bytes: u64,
    pub complete: bool,
    /// Unix seconds.
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptFiles {
    pub files: Vec<KeptFile>,
    pub used_bytes: u64,
    pub quota_bytes: u64,
}

#[derive(Deserialize)]
struct KeptFileBody {
    file_id: String,
    size_bytes: u64,
    complete: bool,
    created_at: i64,
}

#[derive(Deserialize)]
struct KeptFilesBody {
    files: Vec<KeptFileBody>,
    used_bytes: u64,
    quota_bytes: u64,
}

/// How to reach a device, as it published it. Hints only: a connection must still
/// prove the device's key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presence {
    pub relay_url: Option<String>,
    pub endpoints: Vec<String>,
}

/// A signal waiting on the server, before its signature is checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedSignal {
    pub signal_id: i64,
    /// The sender as the server reports it.
    pub sender: DeviceId,
    pub kind: String,
    pub signed: Vec<u8>,
}

#[derive(Deserialize)]
struct PresenceBody {
    relay_url: Option<String>,
    #[serde(default)]
    endpoints: Vec<String>,
}

#[derive(Deserialize)]
struct SignalBody {
    signal_id: i64,
    sender_device_id: String,
    kind: String,
    payload: Value,
}

#[derive(Debug, Clone)]
pub struct LinkRequest {
    pub size_bytes: u64,
    pub chunk_size: u32,
    pub chunk_count: u32,
    pub cipher: u16,
    /// Clamped by the server to the plan's maximum; `None` takes that maximum.
    pub expires_days: Option<u32>,
    /// `None` allows unlimited downloads until the link expires.
    pub max_downloads: Option<u32>,
}

/// A link as its owner sees it. The key is not here: it exists only in the URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkInfo {
    pub link_id: [u8; 16],
    pub size_bytes: u64,
    pub chunk_count: u32,
    /// As the server formats it, for display.
    pub expires_at: String,
    pub completed: bool,
    pub download_count: u32,
    pub max_downloads: Option<u32>,
}

/// A live link's layout, as anyone with the link sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicLink {
    pub cipher: u16,
    pub chunk_size: u32,
    pub chunk_count: u32,
    pub size_bytes: u64,
}

#[derive(Deserialize)]
struct LinkRecord {
    link_id: String,
    size_bytes: i64,
    chunk_count: i64,
    expires_at: String,
    completed: bool,
    download_count: i64,
    max_downloads: Option<i64>,
}

impl LinkRecord {
    fn into_info(self) -> Result<LinkInfo> {
        let bad = |what: &str| NetError::Protocol(format!("invalid link {what}"));
        Ok(LinkInfo {
            link_id: unhex_array(&self.link_id).ok_or_else(|| bad("id"))?,
            size_bytes: u64::try_from(self.size_bytes).map_err(|_| bad("size"))?,
            chunk_count: u32::try_from(self.chunk_count).map_err(|_| bad("chunk count"))?,
            expires_at: self.expires_at,
            completed: self.completed,
            download_count: u32::try_from(self.download_count)
                .map_err(|_| bad("download count"))?,
            max_downloads: self
                .max_downloads
                .map(|max| u32::try_from(max).map_err(|_| bad("download limit")))
                .transpose()?,
        })
    }
}

#[derive(Deserialize)]
struct PublicLinkRecord {
    cipher: i64,
    chunk_size: i64,
    chunk_count: i64,
    size_bytes: i64,
}

#[derive(Clone, Copy)]
enum Body<'a> {
    None,
    Json(&'a Value),
    Bytes(&'a [u8]),
}

/// A completed mailbox share waiting for this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxEntry {
    pub share_id: ShareId,
    pub sender_device: DeviceId,
    /// Ciphertext bytes.
    pub size_bytes: u64,
    pub chunk_count: u32,
}

#[derive(Deserialize)]
struct ChunkUrlsRecord {
    expires_at: i64,
    urls: Vec<ChunkUrlRecord>,
}

#[derive(Deserialize)]
struct ChunkUrlRecord {
    index: u32,
    url: String,
}

#[derive(Deserialize)]
struct InboxRecord {
    share_id: String,
    sender_device: String,
    size_bytes: i64,
    chunk_count: i64,
}

#[derive(Deserialize)]
struct MailboxShareRecord {
    header: String,
}

#[derive(Deserialize)]
struct DownloadedRecord {
    remaining: i64,
}

#[derive(Deserialize)]
struct AccountRecord {
    user_id: String,
}

#[derive(Deserialize)]
struct ChainBody {
    chain: Vec<String>,
}

#[derive(Deserialize)]
struct ChallengeRecord {
    nonce: String,
}

#[derive(Deserialize)]
struct TokenRecord {
    token: String,
    expires_in: i64,
}

/// The account's use of its plan's server allowances.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Usage {
    pub plan_id: String,
    pub mailbox_used_bytes: u64,
    pub mailbox_quota_bytes: u64,
    pub mailbox_shares: u64,
    pub mailbox_share_bytes: u64,
    pub recipients_per_share: u32,
    pub share_expiry_days: u32,
    pub active_share_links: u64,
    /// `None` means unlimited.
    pub active_share_links_limit: Option<u32>,
    pub link_share_bytes: u64,
    pub kept_files_used_bytes: u64,
    pub kept_files_quota_bytes: u64,
}

/// What `GET /billing/purchase-options` returns.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PurchaseOptions {
    /// Stripe Checkout is available.
    pub stripe: bool,
    pub play: Option<StoreOptions>,
    pub storekit: Option<StoreOptions>,
}

/// A store's products and the account identifier to buy them with.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StoreOptions {
    pub product_ids: Vec<String>,
    pub account_token: String,
}

#[derive(Deserialize)]
struct UrlRecord {
    url: String,
}

#[derive(Deserialize)]
struct EntitlementRecord {
    plan_id: String,
    limits: Value,
    #[serde(default)]
    valid_until_unix: Option<i64>,
}

impl EntitlementRecord {
    fn into_entitlement(self) -> Result<Entitlement> {
        let record = self;
        let limit = |name: &str| {
            record
                .limits
                .get(name)
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    NetError::Protocol(format!("entitlement is missing the {name} limit"))
                })
        };
        let small = |name: &str| {
            limit(name).and_then(|value| {
                u32::try_from(value)
                    .map_err(|_| NetError::Protocol(format!("{name} limit is out of range")))
            })
        };
        Ok(Entitlement {
            mailbox_share_bytes: limit("mailbox_share_bytes")?,
            mailbox_quota_bytes: limit("mailbox_quota_bytes")?,
            share_expiry_days: small("share_expiry_days")?,
            recipients_per_share: small("recipients_per_share")?,
            // Absent or null means unlimited.
            active_share_links: match record.limits.get("active_share_links") {
                None | Some(Value::Null) => None,
                Some(_) => Some(small("active_share_links")?),
            },
            link_share_bytes: limit("link_share_bytes")?,
            valid_until: record
                .valid_until_unix
                .and_then(|seconds| u64::try_from(seconds).ok()),
            plan_id: record.plan_id,
        })
    }
}

/// One page of a document's ops as `(seq, item)`, and whether more follow.
pub type OpPage = (Vec<(u64, Vec<u8>)>, bool);

/// Longest long poll a client asks for; below the request timeout.
pub const MAX_WAIT_SECONDS: u64 = 20;
const CLIPBOARD_SEQ_HEADER: &str = "sharely-clipboard-seq";

struct Reply {
    status: u16,
    clipboard_seq: Option<String>,
    body: Vec<u8>,
}

/// The `{"seq": N}` the server returns for a posted clipboard item or op.
fn sequence(body: &[u8]) -> Result<u64> {
    #[derive(Deserialize)]
    struct Posted {
        seq: i64,
    }
    let posted: Posted = serde_json::from_slice(body)
        .map_err(|error| NetError::Protocol(format!("unexpected response: {error}")))?;
    u64::try_from(posted.seq).map_err(|_| NetError::Protocol("negative sequence".into()))
}

fn crash_report_body(
    app: &str,
    version: &str,
    message: &str,
    stack: &str,
    occurred_at: i64,
) -> Result<Value> {
    let valid = |text: &str, max: usize| {
        !text.trim().is_empty()
            && text.chars().count() <= max
            && !text.chars().any(|character| character == '\0')
    };
    if !valid(app, 128)
        || !valid(version, 64)
        || !valid(message, 4096)
        || !valid(stack, 8192)
        || occurred_at < 0
    {
        return Err(NetError::Protocol(
            "crash report is empty or invalid".into(),
        ));
    }
    let body = json!({
        "app": app.trim(),
        "version": version.trim(),
        "message": message.trim(),
        "stack": stack.trim(),
        "occurred_at": occurred_at,
    });
    if serde_json::to_vec(&body).is_ok_and(|bytes| bytes.len() <= MAX_CRASH_REPORT_BYTES) {
        Ok(body)
    } else {
        Err(NetError::Protocol("crash report is too large".into()))
    }
}

fn chain_body(chain: &[ChainEntry]) -> Result<Value> {
    let entries = chain
        .iter()
        .map(|entry| proto::encode(entry).map(|bytes| hex(&bytes)))
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| NetError::Protocol("chain entry could not be encoded".into()))?;
    Ok(json!({ "chain": entries }))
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

fn unhex_array<const N: usize>(text: &str) -> Option<[u8; N]> {
    unhex(text)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_urls_must_be_https_unless_loopback() {
        assert_eq!(
            normalize_base_url("https://api.sharely.dev/").unwrap(),
            "https://api.sharely.dev"
        );
        assert_eq!(
            normalize_base_url("http://127.0.0.1:8080").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert!(normalize_base_url("http://localhost:8080").is_ok());
        assert!(normalize_base_url("http://[::1]:8080").is_ok());
        for bad in [
            "http://api.sharely.dev",
            "http://127.0.0.1.evil.test",
            "http://localhost.evil.test:80",
            "http://user@localhost",
            "ftp://localhost",
            "api.sharely.dev",
            "https://",
            "https://host/?q=1",
        ] {
            assert!(normalize_base_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn crash_report_bodies_are_bounded_and_non_empty() {
        let body = crash_report_body("android", "0.1.0", "java.lang.Error", "at Main", 42).unwrap();
        assert_eq!(body["app"], "android");
        assert_eq!(body["occurred_at"], 42);
        assert!(crash_report_body("android", "0.1.0", " ", "at Main", 42).is_err());
        assert!(crash_report_body("android", "0.1.0", "error", "", 42).is_err());
        assert!(crash_report_body("android", "0.1.0", "error", "at Main", -1).is_err());
        assert!(crash_report_body("android", "0.1.0", "error", &"x".repeat(20_000), 42).is_err());
    }

    #[test]
    fn hex_round_trips_and_rejects_garbage() {
        assert_eq!(
            unhex(&hex(&[0, 1, 0xfe, 0xff])).unwrap(),
            [0, 1, 0xfe, 0xff]
        );
        assert!(unhex("abc").is_none());
        assert!(unhex("zz").is_none());
    }
}
