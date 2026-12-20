//! Google sign-in for the Play Developer API, and checking the OIDC tokens
//! Pub/Sub attaches to the notifications it pushes.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::{Value, json};

use super::PaymentError;

pub const GOOGLE_CERTS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
/// Google rotates its signing keys about weekly; refetch hourly at most.
const CERTS_LIFETIME: Duration = Duration::from_secs(3600);
/// Clock skew allowed on `exp` and `iat`.
const SKEW_SECONDS: i64 = 60;

/// A Google service-account JSON key.
#[derive(Clone, Deserialize)]
pub struct ServiceAccount {
    pub client_email: String,
    /// RSA private key, PKCS#8 PEM.
    pub private_key: String,
    pub token_uri: String,
}

impl ServiceAccount {
    pub fn from_json(json: &str) -> Result<Self> {
        serde_json::from_str(json).context("not a service-account key")
    }
}

/// Access tokens for one service account and scope, cached until shortly before
/// they expire.
pub struct TokenSource {
    account: ServiceAccount,
    key: rsa::pkcs1v15::SigningKey<rsa::sha2::Sha256>,
    scope: &'static str,
    cached: Mutex<Option<(String, Instant)>>,
}

impl TokenSource {
    pub fn new(account: ServiceAccount, scope: &'static str) -> Result<Self> {
        use rsa::pkcs8::DecodePrivateKey;
        let key = rsa::RsaPrivateKey::from_pkcs8_pem(&account.private_key)
            .context("the service-account key is not a PKCS#8 RSA key")?;
        Ok(Self {
            account,
            key: rsa::pkcs1v15::SigningKey::new(key),
            scope,
            cached: Mutex::new(None),
        })
    }

    pub async fn token(&self, client: &reqwest::Client) -> Result<String, PaymentError> {
        if let Some((token, until)) = self.cached.lock().expect("token cache").clone()
            && Instant::now() < until
        {
            return Ok(token);
        }
        let now = super::unix_now();
        let header = json!({ "alg": "RS256", "typ": "JWT" });
        let claims = json!({
            "iss": self.account.client_email,
            "scope": self.scope,
            "aud": self.account.token_uri,
            "iat": now,
            "exp": now + 3600,
        });
        let signing_input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let signature = {
            use rsa::signature::{SignatureEncoding, Signer};
            self.key.sign(signing_input.as_bytes()).to_vec()
        };
        let assertion = format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(signature));
        let response = client
            .post(&self.account.token_uri)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!(
                "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={assertion}"
            ))
            .send()
            .await
            .map_err(|error| PaymentError::Provider(format!("Google sign-in: {error}")))?;
        if !response.status().is_success() {
            return Err(PaymentError::Provider(format!(
                "Google sign-in answered {}",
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
            .map_err(|error| PaymentError::Provider(format!("Google sign-in: {error}")))?;
        let lifetime = Duration::from_secs(issued.expires_in.saturating_sub(300).max(60));
        *self.cached.lock().expect("token cache") =
            Some((issued.access_token.clone(), Instant::now() + lifetime));
        Ok(issued.access_token)
    }

    /// Drop the cached token after the API refused it.
    pub fn forget(&self) {
        *self.cached.lock().expect("token cache") = None;
    }
}

/// Checks the `Authorization: Bearer` token Pub/Sub sends with each push: an
/// OIDC ID token signed by Google, for our endpoint, on behalf of the service
/// account configured on the push subscription.
pub struct OidcVerifier {
    certs_url: String,
    audience: String,
    email: String,
    keys: Mutex<Option<(HashMap<String, rsa::RsaPublicKey>, Instant)>>,
}

impl OidcVerifier {
    pub fn new(certs_url: String, audience: String, email: String) -> Self {
        Self {
            certs_url,
            audience,
            email,
            keys: Mutex::new(None),
        }
    }

    pub async fn verify(
        &self,
        client: &reqwest::Client,
        jwt: &str,
        now_unix: i64,
    ) -> Result<(), PaymentError> {
        let invalid = PaymentError::Unauthenticated;
        let mut parts = jwt.split('.');
        let (Some(header_b64), Some(claims_b64), Some(signature_b64), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(invalid);
        };
        let decode = |part: &str| -> Option<Value> {
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).ok()?).ok()
        };
        let (Some(header), Some(claims)) = (decode(header_b64), decode(claims_b64)) else {
            return Err(invalid);
        };
        let Ok(signature) = URL_SAFE_NO_PAD.decode(signature_b64) else {
            return Err(invalid);
        };
        if header["alg"] != "RS256" {
            return Err(invalid);
        }
        let kid = header["kid"]
            .as_str()
            .ok_or(PaymentError::Unauthenticated)?;
        let key = self.key(client, kid).await?;
        {
            use rsa::signature::Verifier;
            let key = rsa::pkcs1v15::VerifyingKey::<rsa::sha2::Sha256>::new(key);
            let signature = rsa::pkcs1v15::Signature::try_from(signature.as_slice())
                .map_err(|_| PaymentError::Unauthenticated)?;
            key.verify(format!("{header_b64}.{claims_b64}").as_bytes(), &signature)
                .map_err(|_| PaymentError::Unauthenticated)?;
        }
        let issuer_ok = matches!(
            claims["iss"].as_str(),
            Some("https://accounts.google.com" | "accounts.google.com")
        );
        let audience_ok = claims["aud"].as_str() == Some(self.audience.as_str());
        let email_ok = claims["email"].as_str() == Some(self.email.as_str())
            && claims["email_verified"] == json!(true);
        let exp = claims["exp"].as_i64().unwrap_or(0);
        let iat = claims["iat"].as_i64().unwrap_or(i64::MAX);
        let fresh = exp + SKEW_SECONDS > now_unix && iat - SKEW_SECONDS <= now_unix;
        if issuer_ok && audience_ok && email_ok && fresh {
            Ok(())
        } else {
            Err(PaymentError::Unauthenticated)
        }
    }

    /// The signing key `kid`, refetching Google's keys when it is unknown or the
    /// cached set is old.
    async fn key(
        &self,
        client: &reqwest::Client,
        kid: &str,
    ) -> Result<rsa::RsaPublicKey, PaymentError> {
        let cached = self.keys.lock().expect("key cache").clone();
        if let Some((keys, fetched)) = &cached
            && let Some(key) = keys.get(kid)
            && fetched.elapsed() < CERTS_LIFETIME
        {
            return Ok(key.clone());
        }
        // Refetch at most once a minute for an unknown kid, so forged tokens
        // cannot make us hammer Google.
        if let Some((keys, fetched)) = &cached
            && fetched.elapsed() < Duration::from_secs(60)
        {
            return keys.get(kid).cloned().ok_or(PaymentError::Unauthenticated);
        }
        let response = client
            .get(&self.certs_url)
            .send()
            .await
            .map_err(|error| PaymentError::Provider(format!("Google certificates: {error}")))?;
        if !response.status().is_success() {
            return Err(PaymentError::Provider(format!(
                "Google certificates answered {}",
                response.status().as_u16()
            )));
        }
        let set: Value = response
            .json()
            .await
            .map_err(|error| PaymentError::Provider(format!("Google certificates: {error}")))?;
        let keys = parse_jwks(&set);
        let found = keys.get(kid).cloned();
        *self.keys.lock().expect("key cache") = Some((keys, Instant::now()));
        found.ok_or(PaymentError::Unauthenticated)
    }
}

fn parse_jwks(set: &Value) -> HashMap<String, rsa::RsaPublicKey> {
    let mut keys = HashMap::new();
    for key in set["keys"].as_array().into_iter().flatten() {
        if key["kty"] != "RSA" {
            continue;
        }
        let (Some(kid), Some(n), Some(e)) =
            (key["kid"].as_str(), key["n"].as_str(), key["e"].as_str())
        else {
            continue;
        };
        let (Ok(n), Ok(e)) = (URL_SAFE_NO_PAD.decode(n), URL_SAFE_NO_PAD.decode(e)) else {
            continue;
        };
        if let Ok(public) = rsa::RsaPublicKey::new(
            rsa::BigUint::from_bytes_be(&n),
            rsa::BigUint::from_bytes_be(&e),
        ) {
            keys.insert(kid.to_owned(), public);
        }
    }
    keys
}
