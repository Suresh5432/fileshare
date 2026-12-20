//! Where chunk ciphertext lives: inline in Postgres (the default) or in an
//! S3-compatible bucket (AWS S3, Cloudflare R2, MinIO, ...).
//!
//! Chunk rows stay in Postgres either way: they carry ownership, sizes and
//! expiry, and their foreign keys cascade. A row holds either `ciphertext` or
//! `object_key`. Every upload writes a fresh random key, so a chunk is never
//! overwritten in place; when a row is deleted or its key replaced, a trigger
//! queues the old key in `blob_deletions` and [`run_blob_deletions`] removes the
//! object. Objects are only ever read through a row, so an object whose row is
//! gone is unreachable even before it is deleted.
//!
//! Configure the bucket with `SHARELY_S3_ENDPOINT` (for example
//! `https://s3.eu-central-1.amazonaws.com`), `SHARELY_S3_BUCKET`,
//! `SHARELY_S3_REGION`, `SHARELY_S3_ACCESS_KEY_ID` and
//! `SHARELY_S3_SECRET_ACCESS_KEY`; `SHARELY_S3_VIRTUAL_HOSTED=1` addresses the
//! bucket as `bucket.host` instead of `host/bucket`.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use axum::body::Bytes;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// An S3-compatible bucket.
#[derive(Clone)]
pub struct S3Config {
    /// Scheme and host, optionally with a port: `https://s3.amazonaws.com`.
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    /// `bucket.host` instead of `host/bucket`.
    pub virtual_hosted: bool,
}

impl S3Config {
    /// `None` when `SHARELY_S3_BUCKET` is unset; an error when it is set but the
    /// rest is incomplete.
    pub fn from_env() -> Result<Option<Self>> {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let Some(bucket) = var("SHARELY_S3_BUCKET") else {
            return Ok(None);
        };
        let required = |name: &str| {
            var(name).with_context(|| format!("{name} must be set with SHARELY_S3_BUCKET"))
        };
        Ok(Some(Self {
            endpoint: required("SHARELY_S3_ENDPOINT")?,
            bucket,
            region: var("SHARELY_S3_REGION").unwrap_or_else(|| "us-east-1".into()),
            access_key_id: required("SHARELY_S3_ACCESS_KEY_ID")?,
            secret_access_key: required("SHARELY_S3_SECRET_ACCESS_KEY")?,
            virtual_hosted: var("SHARELY_S3_VIRTUAL_HOSTED").as_deref() == Some("1"),
        }))
    }
}

/// The chunk store. Cheap to clone.
#[derive(Clone, Default)]
pub struct BlobStore {
    s3: Option<Arc<S3Client>>,
}

/// Ciphertext ready to be recorded in a chunk row.
pub struct Staged {
    /// Set when the ciphertext stays in Postgres.
    pub inline: Option<Bytes>,
    /// Set when it was written to the bucket.
    pub object_key: Option<String>,
    pub len: i32,
}

impl BlobStore {
    /// Keep ciphertext in Postgres.
    pub fn postgres() -> Self {
        Self::default()
    }

    pub fn s3(config: S3Config) -> Result<Self> {
        Ok(Self {
            s3: Some(Arc::new(S3Client::new(config)?)),
        })
    }

    /// The bucket from `SHARELY_S3_*`, or Postgres when none is configured.
    pub fn from_env() -> Result<Self> {
        match S3Config::from_env()? {
            Some(config) => Self::s3(config),
            None => Ok(Self::postgres()),
        }
    }

    pub fn uses_object_storage(&self) -> bool {
        self.s3.is_some()
    }

    /// Store a chunk's ciphertext before its row is written. `kind` groups the
    /// objects by table (`mailbox`, `links`, `files`).
    pub async fn stage(&self, kind: &str, bytes: Bytes) -> Result<Staged> {
        let len = i32::try_from(bytes.len()).context("chunk too large")?;
        let Some(s3) = &self.s3 else {
            return Ok(Staged {
                inline: Some(bytes),
                object_key: None,
                len,
            });
        };
        let key = format!("{kind}/{}", hex(&crypto::random_key()));
        s3.put(&key, bytes).await?;
        Ok(Staged {
            inline: None,
            object_key: Some(key),
            len,
        })
    }

    /// Read a chunk from its row's `ciphertext` or `object_key`.
    pub async fn load(&self, inline: Option<Vec<u8>>, object_key: Option<String>) -> Result<Bytes> {
        if let Some(bytes) = inline {
            return Ok(Bytes::from(bytes));
        }
        let key = object_key.context("chunk row holds neither ciphertext nor an object key")?;
        let s3 = self
            .s3
            .as_ref()
            .context("a chunk is in object storage, but SHARELY_S3_BUCKET is not configured")?;
        s3.get(&key).await
    }
}

impl Staged {
    /// The row was not written: queue the object for deletion.
    pub async fn abandon(self, pool: &PgPool) {
        if let Some(key) = self.object_key
            && let Err(error) = queue_deletion(pool, &key).await
        {
            tracing::warn!(%error, "could not queue an unused chunk object for deletion");
        }
    }
}

async fn queue_deletion(pool: &PgPool, key: &str) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO blob_deletions (object_key) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(key)
        .execute(pool)
        .await
        .map(drop)
}

/// Results of one deletion pass.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BlobDeletionReport {
    pub deleted: u64,
    pub failed: u64,
}

/// Delete up to `batch` queued objects. Does nothing without a bucket: the
/// queue waits until one is configured again.
pub async fn run_blob_deletions(
    pool: &PgPool,
    store: &BlobStore,
    batch: i64,
) -> Result<BlobDeletionReport, sqlx::Error> {
    let mut report = BlobDeletionReport::default();
    let Some(s3) = &store.s3 else {
        return Ok(report);
    };
    let mut transaction = pool.begin().await?;
    let due = sqlx::query(
        "SELECT object_key FROM blob_deletions
         WHERE next_attempt_at <= now()
         ORDER BY next_attempt_at LIMIT $1
         FOR UPDATE SKIP LOCKED",
    )
    .bind(batch)
    .fetch_all(&mut *transaction)
    .await?;
    for row in due {
        let key: String = row.get("object_key");
        match s3.delete(&key).await {
            Ok(()) => {
                sqlx::query("DELETE FROM blob_deletions WHERE object_key = $1")
                    .bind(&key)
                    .execute(&mut *transaction)
                    .await?;
                report.deleted += 1;
            }
            Err(error) => {
                sqlx::query(
                    "UPDATE blob_deletions
                     SET attempts = attempts + 1, last_error = $2,
                         next_attempt_at = now() + make_interval(secs => least(3600, 30 * 2 ^ least(attempts, 7)))
                     WHERE object_key = $1",
                )
                .bind(&key)
                .bind(error.to_string())
                .execute(&mut *transaction)
                .await?;
                report.failed += 1;
            }
        }
    }
    transaction.commit().await?;
    Ok(report)
}

/// A minimal S3 client: PUT, GET and DELETE of single objects, signed with
/// AWS Signature Version 4.
struct S3Client {
    config: S3Config,
    client: reqwest::Client,
    /// `https://host[:port]` with the bucket in the host or the path.
    base: String,
    host: String,
    path_prefix: String,
}

impl S3Client {
    fn new(config: S3Config) -> Result<Self> {
        let endpoint = reqwest::Url::parse(&config.endpoint).context("SHARELY_S3_ENDPOINT")?;
        let scheme = endpoint.scheme();
        if scheme != "https" && scheme != "http" {
            bail!("SHARELY_S3_ENDPOINT must be an http or https URL");
        }
        let Some(endpoint_host) = endpoint.host_str() else {
            bail!("SHARELY_S3_ENDPOINT has no host");
        };
        let port = endpoint
            .port()
            .map(|port| format!(":{port}"))
            .unwrap_or_default();
        if config.bucket.is_empty()
            || !config
                .bucket
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        {
            bail!("SHARELY_S3_BUCKET is not a valid bucket name");
        }
        let (host, path_prefix) = if config.virtual_hosted {
            (
                format!("{}.{endpoint_host}{port}", config.bucket),
                String::new(),
            )
        } else {
            (
                format!("{endpoint_host}{port}"),
                format!("/{}", config.bucket),
            )
        };
        let base = format!("{scheme}://{host}");
        // ring, as in `sharely-net` and the push sender.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .context("TLS setup")?
            .with_root_certificates(rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            })
            .with_no_client_auth();
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .timeout(REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context("HTTP client")?;
        Ok(Self {
            config,
            client,
            base,
            host,
            path_prefix,
        })
    }

    fn request(
        &self,
        method: reqwest::Method,
        key: &str,
        payload: &[u8],
    ) -> reqwest::RequestBuilder {
        let path = format!("{}/{}", self.path_prefix, uri_encode_path(key));
        let payload_hash = hex(&Sha256::digest(payload));
        let amz_date = amz_date(SystemTime::now());
        let authorization = sign(
            &SigningInput {
                method: method.as_str(),
                host: &self.host,
                path: &path,
                headers: &[],
                payload_hash: &payload_hash,
                amz_date: &amz_date,
            },
            &self.config,
        );
        self.client
            .request(method, format!("{}{path}", self.base))
            .header("authorization", authorization)
            .header("x-amz-content-sha256", payload_hash)
            .header("x-amz-date", amz_date)
    }

    async fn put(&self, key: &str, bytes: Bytes) -> Result<()> {
        let response = self
            .request(reqwest::Method::PUT, key, &bytes)
            .header("content-type", "application/octet-stream")
            .body(bytes)
            .send()
            .await
            .context("object storage PUT")?;
        check(response, "PUT").await.map(drop)
    }

    async fn get(&self, key: &str) -> Result<Bytes> {
        let response = self
            .request(reqwest::Method::GET, key, b"")
            .send()
            .await
            .context("object storage GET")?;
        check(response, "GET")
            .await?
            .bytes()
            .await
            .context("object storage GET body")
    }

    /// Deleting a missing object succeeds, as S3 does.
    async fn delete(&self, key: &str) -> Result<()> {
        let response = self
            .request(reqwest::Method::DELETE, key, b"")
            .send()
            .await
            .context("object storage DELETE")?;
        if response.status().as_u16() == 404 {
            return Ok(());
        }
        check(response, "DELETE").await.map(drop)
    }
}

async fn check(response: reqwest::Response, what: &str) -> Result<reqwest::Response> {
    if response.status().is_success() {
        return Ok(response);
    }
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    let code = body
        .split_once("<Code>")
        .and_then(|(_, rest)| rest.split_once("</Code>"))
        .map(|(code, _)| code)
        .unwrap_or("");
    bail!("object storage {what} answered {status} {code}")
}

struct SigningInput<'a> {
    method: &'a str,
    host: &'a str,
    /// Already URI-encoded.
    path: &'a str,
    /// Extra signed headers, lowercase names, beyond host and the x-amz ones.
    headers: &'a [(&'a str, &'a str)],
    payload_hash: &'a str,
    /// `YYYYMMDDTHHMMSSZ`.
    amz_date: &'a str,
}

/// The `Authorization` header for a request without a query string.
fn sign(input: &SigningInput, config: &S3Config) -> String {
    let mut headers: Vec<(&str, &str)> = vec![
        ("host", input.host),
        ("x-amz-content-sha256", input.payload_hash),
        ("x-amz-date", input.amz_date),
    ];
    headers.extend_from_slice(input.headers);
    headers.sort_by(|a, b| a.0.cmp(b.0));
    let canonical_headers: String = headers
        .iter()
        .map(|(name, value)| format!("{name}:{}\n", value.trim()))
        .collect();
    let signed_headers = headers
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(";");
    let canonical_request = format!(
        "{}\n{}\n\n{canonical_headers}\n{signed_headers}\n{}",
        input.method, input.path, input.payload_hash
    );
    let date = &input.amz_date[..8];
    let scope = format!("{date}/{}/s3/aws4_request", config.region);
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{scope}\n{}",
        input.amz_date,
        hex(&Sha256::digest(canonical_request.as_bytes()))
    );
    let mut key = hmac(
        format!("AWS4{}", config.secret_access_key).as_bytes(),
        date.as_bytes(),
    );
    for part in [config.region.as_str(), "s3", "aws4_request"] {
        key = hmac(&key, part.as_bytes());
    }
    let signature = hex(&hmac(&key, string_to_sign.as_bytes()));
    format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        config.access_key_id
    )
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// S3's URI encoding of an object key: every byte but unreserved ones and `/`.
fn uri_encode_path(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for byte in key.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `YYYYMMDDTHHMMSSZ` in UTC.
fn amz_date(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default();
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The "GET Object" example of AWS's Signature Version 4 documentation
    /// ("Authenticating Requests: Using the Authorization Header").
    #[test]
    fn signatures_match_the_aws_example() {
        let config = S3Config {
            endpoint: "https://s3.amazonaws.com".into(),
            bucket: "examplebucket".into(),
            region: "us-east-1".into(),
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            virtual_hosted: true,
        };
        let authorization = sign(
            &SigningInput {
                method: "GET",
                host: "examplebucket.s3.amazonaws.com",
                path: "/test.txt",
                headers: &[("range", "bytes=0-9")],
                payload_hash: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                amz_date: "20130524T000000Z",
            },
            &config,
        );
        assert_eq!(
            authorization,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, \
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn dates_and_keys_are_encoded_as_s3_expects() {
        assert_eq!(amz_date(UNIX_EPOCH), "19700101T000000Z");
        assert_eq!(
            amz_date(UNIX_EPOCH + Duration::from_secs(1_369_353_600)),
            "20130524T000000Z"
        );
        // 2024-02-29 23:59:59, a leap day.
        assert_eq!(
            amz_date(UNIX_EPOCH + Duration::from_secs(1_709_251_199)),
            "20240229T235959Z"
        );
        assert_eq!(uri_encode_path("mailbox/ab-c_1.~"), "mailbox/ab-c_1.~");
        assert_eq!(uri_encode_path("a b+c"), "a%20b%2Bc");
    }

    #[test]
    fn configuration_is_checked() {
        let config = |endpoint: &str, bucket: &str| S3Config {
            endpoint: endpoint.into(),
            bucket: bucket.into(),
            region: "us-east-1".into(),
            access_key_id: "id".into(),
            secret_access_key: "secret".into(),
            virtual_hosted: false,
        };
        assert!(S3Client::new(config("ftp://x", "bucket")).is_err());
        assert!(S3Client::new(config("http://127.0.0.1:9000", "Bad_Bucket")).is_err());
        let client = S3Client::new(config("http://127.0.0.1:9000", "sharely")).unwrap();
        assert_eq!(client.host, "127.0.0.1:9000");
        assert_eq!(client.path_prefix, "/sharely");
        let hosted = S3Client::new(S3Config {
            virtual_hosted: true,
            ..config("https://s3.eu-central-1.amazonaws.com", "sharely")
        })
        .unwrap();
        assert_eq!(hosted.base, "https://sharely.s3.eu-central-1.amazonaws.com");
        assert_eq!(hosted.path_prefix, "");
    }
}
