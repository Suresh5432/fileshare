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
use crypto::keys::{DeviceKeys, SignContext, auth_message};
use proto::{ChainEntry, DeviceId, Entitlement, ShareHeader, ShareId};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use thiserror::Error;

/// Sign in again when the token has less than this left.
const TOKEN_REFRESH_MARGIN: Duration = Duration::from_secs(60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Large enough for the biggest mailbox chunk the server accepts (16 MiB).
const MAX_RESPONSE_BYTES: u64 = 17 * 1024 * 1024;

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

    /// `GET /billing/entitlement` for the signed-in device's account.
    pub fn entitlement(&self, keys: &DeviceKeys) -> Result<Entitlement> {
        let record: EntitlementRecord =
            self.authorized(keys, "GET", "/billing/entitlement", None)?;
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
            ("POST" | "PUT", body) => {
                let mut request = if method == "POST" {
                    self.agent.post(&url)
                } else {
                    self.agent.put(&url)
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
        Ok(bytes)
    }

    /// `exchange` as the signed-in device, signing in again once on a 401.
    fn authorized_exchange(
        &self,
        keys: &DeviceKeys,
        method: &str,
        path: &str,
        body: Body,
    ) -> Result<Vec<u8>> {
        let token = self.token(keys)?;
        match self.exchange(method, path, Some(&token), body) {
            Err(error) if error.status() == Some(401) => {
                let token = self.new_session(keys)?;
                self.exchange(method, path, Some(&token), body)
            }
            other => other,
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

#[derive(Deserialize)]
struct EntitlementRecord {
    plan_id: String,
    limits: Value,
    #[serde(default)]
    valid_until_unix: Option<i64>,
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
    fn hex_round_trips_and_rejects_garbage() {
        assert_eq!(
            unhex(&hex(&[0, 1, 0xfe, 0xff])).unwrap(),
            [0, 1, 0xfe, 0xff]
        );
        assert!(unhex("abc").is_none());
        assert!(unhex("zz").is_none());
    }
}
