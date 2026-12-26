//! Per-client request rate limits.
//!
//! Each client address gets two token buckets: a strict one for the endpoints
//! that create accounts or issue sign-in tokens, and a generous one for
//! everything else, sized so a large download through 4 MiB chunks is not
//! slowed. IPv6 clients are grouped by /64, since one host usually holds a whole
//! /64. Behind a reverse proxy the client address comes from the last
//! `X-Forwarded-For` entry, which only that proxy can have written; enable it
//! only when the server is reachable through the proxy alone.
//!
//! By default the buckets live in each process, so N instances behind a load
//! balancer allow N times the limit. `SHARELY_RATE_LIMITS=shared` keeps them in
//! Postgres instead (GCRA, one row per client and class). To avoid a database
//! write per request, an instance takes a lease of several tokens at once and
//! spends them locally: at most one lease per instance and client is admitted
//! beyond the shared limit. Sign-in leases one token at a time, so it is exact.
//! When the database cannot be reached, the per-process buckets take over.

use axum::{
    Json,
    body::Body,
    extract::{ConnectInfo, State},
    http::{HeaderValue, Request, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use sqlx::PgPool;

use crate::ApiError;

/// Size and refill rate of one bucket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bucket {
    /// Requests allowed at once.
    pub burst: u32,
    /// Requests regained per second.
    pub per_second: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RateLimits {
    /// Account creation, sign-in challenges and tokens.
    pub sign_in: Bucket,
    /// Every other route.
    pub general: Bucket,
    /// Take the client address from the last `X-Forwarded-For` entry.
    pub trust_forwarded_for: bool,
    /// Keep the buckets in Postgres, shared by every instance.
    pub shared: bool,
    /// A shared take slower than this falls back to the per-process bucket.
    pub shared_timeout: Duration,
}

impl Default for RateLimits {
    fn default() -> Self {
        Self {
            sign_in: Bucket {
                burst: 20,
                per_second: 0.5,
            },
            general: Bucket {
                burst: 600,
                per_second: 50.0,
            },
            trust_forwarded_for: false,
            shared: false,
            shared_timeout: Duration::from_millis(250),
        }
    }
}

impl RateLimits {
    /// The defaults, unless `SHARELY_RATE_LIMITS=off`; `SHARELY_RATE_LIMITS=shared`
    /// shares them between instances. `SHARELY_TRUST_PROXY=1` reads client
    /// addresses from `X-Forwarded-For`.
    pub fn from_env() -> Option<Self> {
        let mode = std::env::var("SHARELY_RATE_LIMITS").unwrap_or_default();
        if mode == "off" {
            return None;
        }
        Some(Self {
            trust_forwarded_for: std::env::var("SHARELY_TRUST_PROXY")
                .is_ok_and(|value| value == "1"),
            shared: mode == "shared",
            ..Self::default()
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Class {
    SignIn,
    General,
}

impl Class {
    fn name(self) -> &'static str {
        match self {
            Class::SignIn => "sign_in",
            Class::General => "general",
        }
    }
}

struct Tokens {
    available: f64,
    updated: Instant,
}

/// Tokens leased from the shared bucket and not yet spent.
struct Lease {
    left: u32,
    taken: Instant,
}

/// Shared limiter state; cheap to clone.
#[derive(Clone)]
pub struct RateLimiter {
    limits: Arc<RateLimits>,
    buckets: Arc<Mutex<HashMap<(IpAddr, Class), Tokens>>>,
    shared: Option<PgPool>,
    leases: Arc<Mutex<HashMap<(IpAddr, Class), Lease>>>,
    /// After a database failure, the per-process buckets are used until then.
    shared_down_until: Arc<Mutex<Option<Instant>>>,
}

/// How long to stay on the per-process buckets after a failure.
const SHARED_RETRY_AFTER: Duration = Duration::from_secs(5);

/// Unspent leased tokens are dropped after this long, so an idle client cannot
/// return with a full bucket plus an old lease.
const LEASE_LIFETIME: Duration = Duration::from_secs(10);
/// A general-class lease is this share of the burst.
const LEASE_SHARE: u32 = 20;

/// Forget clients idle this long; their buckets would be full again anyway.
const IDLE: Duration = Duration::from_secs(600);
/// Look for idle clients once the table is this large.
const PRUNE_AT: usize = 50_000;

impl RateLimiter {
    /// Buckets in this process.
    pub fn new(limits: RateLimits) -> Self {
        Self {
            limits: Arc::new(limits),
            buckets: Arc::default(),
            shared: None,
            leases: Arc::default(),
            shared_down_until: Arc::default(),
        }
    }

    /// Buckets in Postgres, shared with every instance using the same database.
    pub fn shared(limits: RateLimits, pool: PgPool) -> Self {
        Self {
            shared: Some(pool),
            ..Self::new(limits)
        }
    }

    fn bucket(&self, class: Class) -> Bucket {
        match class {
            Class::SignIn => self.limits.sign_in,
            Class::General => self.limits.general,
        }
    }

    fn lease_size(&self, class: Class) -> u32 {
        match class {
            Class::SignIn => 1,
            Class::General => (self.limits.general.burst / LEASE_SHARE).max(1),
        }
    }

    /// Take one token from the shared bucket (through a local lease), falling back
    /// to the per-process bucket when the database fails.
    async fn take_shared(
        &self,
        pool: &PgPool,
        client: IpAddr,
        class: Class,
    ) -> Result<(), Duration> {
        let now = Instant::now();
        {
            let mut leases = self.leases.lock().unwrap_or_else(|p| p.into_inner());
            if leases.len() >= PRUNE_AT {
                leases.retain(|_, lease| now.duration_since(lease.taken) < LEASE_LIFETIME);
            }
            if let Some(lease) = leases.get_mut(&(client, class))
                && lease.left > 0
                && now.duration_since(lease.taken) < LEASE_LIFETIME
            {
                lease.left -= 1;
                return Ok(());
            }
        }
        if self
            .shared_down_until
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some_and(|until| now < until)
        {
            return self.take(client, class, now);
        }
        let bucket = self.bucket(class);
        let want = self.lease_size(class).min(bucket.burst.max(1));
        let key = format!("{}:{client}", class.name());
        let taken = tokio::time::timeout(
            self.limits.shared_timeout,
            lease_tokens(pool, &key, bucket, want),
        )
        .await
        .unwrap_or_else(|_| Err(sqlx::Error::PoolTimedOut));
        match taken {
            Ok(Ok(granted)) => {
                if granted > 1 {
                    self.leases
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .insert(
                            (client, class),
                            Lease {
                                left: granted - 1,
                                taken: now,
                            },
                        );
                }
                Ok(())
            }
            Ok(Err(wait)) => Err(wait),
            Err(error) => {
                tracing::warn!(%error, "shared rate limits unavailable; limiting per process");
                *self
                    .shared_down_until
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = Some(now + SHARED_RETRY_AFTER);
                self.take(client, class, now)
            }
        }
    }

    /// Take one token, or say how long until one is available.
    fn take(&self, client: IpAddr, class: Class, now: Instant) -> Result<(), Duration> {
        let bucket = self.bucket(class);
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if buckets.len() >= PRUNE_AT {
            buckets.retain(|_, tokens| now.duration_since(tokens.updated) < IDLE);
        }
        let tokens = buckets.entry((client, class)).or_insert(Tokens {
            available: f64::from(bucket.burst),
            updated: now,
        });
        let elapsed = now.duration_since(tokens.updated).as_secs_f64();
        tokens.available =
            (tokens.available + elapsed * bucket.per_second).min(f64::from(bucket.burst));
        tokens.updated = now;
        if tokens.available >= 1.0 {
            tokens.available -= 1.0;
            Ok(())
        } else {
            let wait = (1.0 - tokens.available) / bucket.per_second.max(f64::MIN_POSITIVE);
            Err(Duration::from_secs_f64(wait.min(3600.0)))
        }
    }

    fn client(&self, request: &Request<Body>) -> Option<IpAddr> {
        if self.limits.trust_forwarded_for
            && let Some(address) = request
                .headers()
                .get_all("x-forwarded-for")
                .iter()
                .next_back()
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.rsplit(',').next())
                .and_then(|value| value.trim().parse::<IpAddr>().ok())
        {
            return Some(address);
        }
        request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(address)| address.ip())
    }
}

/// The network a request came from, as limits count it. `None` when a proxy passed it on
/// that the server was not told to trust: its address would put strangers together.
pub(crate) fn network(
    limiter: Option<&RateLimiter>,
    headers: &axum::http::HeaderMap,
    connection: Option<IpAddr>,
) -> Option<IpAddr> {
    let forwarded = headers.get_all("x-forwarded-for").iter().next_back();
    let address = match forwarded {
        Some(value) if limiter.is_some_and(|limiter| limiter.limits.trust_forwarded_for) => value
            .to_str()
            .ok()
            .and_then(|value| value.rsplit(',').next())
            .and_then(|value| value.trim().parse().ok()),
        Some(_) => None,
        None => connection,
    };
    address.map(client_key)
}

/// Take up to `want` tokens from a shared GCRA bucket: the number granted (at
/// least one), or how long until one is available. Uses the database clock, so
/// instances need not agree on the time.
async fn lease_tokens(
    pool: &PgPool,
    key: &str,
    bucket: Bucket,
    want: u32,
) -> Result<Result<u32, Duration>, sqlx::Error> {
    let step = 1.0 / bucket.per_second.max(1e-6);
    let (granted, wait): (f64, f64) =
        sqlx::query_as("SELECT granted, wait FROM rate_limit_take($1, $2, $3, $4)")
            .bind(key)
            .bind(f64::from(want))
            .bind(f64::from(bucket.burst))
            .bind(step)
            .fetch_one(pool)
            .await?;
    if granted >= 1.0 {
        Ok(Ok(granted as u32))
    } else {
        Ok(Err(Duration::from_secs_f64(wait.clamp(0.0, 3600.0))))
    }
}

/// Group IPv6 clients by /64 and map IPv4-in-IPv6 addresses to IPv4.
fn client_key(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(_) => address,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let segments = v6.segments();
                IpAddr::V6(std::net::Ipv6Addr::new(
                    segments[0],
                    segments[1],
                    segments[2],
                    segments[3],
                    0,
                    0,
                    0,
                    0,
                ))
            }
        },
    }
}

fn class_of(request: &Request<Body>) -> Class {
    let path = request.uri().path();
    let sign_in = (path == "/v1/accounts" && request.method() == axum::http::Method::POST)
        || (path.starts_with("/v1/auth/") && path != "/v1/auth/options")
        // Unauthenticated and stored for a person to read: as strict as sign-in.
        || path == "/v1/deletion-requests"
        // Unauthenticated and reserves storage.
        || path == "/v1/guest/links";
    if sign_in {
        Class::SignIn
    } else {
        Class::General
    }
}

/// The address a limited request counts against, for handlers with limits of their own.
#[derive(Debug, Clone, Copy)]
pub struct Client(pub(crate) IpAddr);

pub(crate) async fn limit(
    State(limiter): State<Option<RateLimiter>>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    let Some(limiter) = limiter else {
        return next.run(request).await;
    };
    // Health checks come from the platform, often from one address.
    if matches!(request.uri().path(), "/healthz" | "/readyz") {
        return next.run(request).await;
    }
    let Some(client) = limiter.client(&request) else {
        // No address to key on (not served with connect info): do not guess.
        return next.run(request).await;
    };
    let (client, class) = (client_key(client), class_of(&request));
    request.extensions_mut().insert(Client(client));
    let taken = match &limiter.shared {
        Some(pool) => limiter.take_shared(pool, client, class).await,
        None => limiter.take(client, class, Instant::now()),
    };
    match taken {
        Ok(()) => next.run(request).await,
        Err(wait) => {
            let mut response = (
                StatusCode::TOO_MANY_REQUESTS,
                Json(ApiError {
                    error: "too many requests; try again later",
                }),
            )
                .into_response();
            let seconds = wait.as_secs().max(1).to_string();
            if let Ok(value) = HeaderValue::from_str(&seconds) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
            response
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bucket_refills_at_its_rate_and_clients_are_separate() {
        let limiter = RateLimiter::new(RateLimits {
            sign_in: Bucket {
                burst: 2,
                per_second: 1.0,
            },
            ..RateLimits::default()
        });
        let start = Instant::now();
        let alice: IpAddr = "203.0.113.1".parse().unwrap();
        let bob: IpAddr = "203.0.113.2".parse().unwrap();
        assert!(limiter.take(alice, Class::SignIn, start).is_ok());
        assert!(limiter.take(alice, Class::SignIn, start).is_ok());
        let wait = limiter.take(alice, Class::SignIn, start).unwrap_err();
        assert!(wait <= Duration::from_secs(1));
        // Other clients and the other class are unaffected.
        assert!(limiter.take(bob, Class::SignIn, start).is_ok());
        assert!(limiter.take(alice, Class::General, start).is_ok());
        // A second later one more request fits.
        let later = start + Duration::from_secs(1);
        assert!(limiter.take(alice, Class::SignIn, later).is_ok());
        assert!(limiter.take(alice, Class::SignIn, later).is_err());
    }

    #[test]
    fn unauthenticated_writes_get_the_strict_bucket() {
        let request = |method: &str, path: &str| {
            Request::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .unwrap()
        };
        assert!(class_of(&request("POST", "/v1/deletion-requests")) == Class::SignIn);
        assert!(class_of(&request("POST", "/v1/auth/token")) == Class::SignIn);
        assert!(class_of(&request("GET", "/account/delete")) == Class::General);
    }

    #[test]
    fn ipv6_clients_share_a_bucket_per_64() {
        let a = client_key("2001:db8:1:2::1".parse().unwrap());
        let b = client_key("2001:db8:1:2:ffff::9".parse().unwrap());
        let c = client_key("2001:db8:1:3::1".parse().unwrap());
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(
            client_key("::ffff:198.51.100.7".parse().unwrap()),
            "198.51.100.7".parse::<IpAddr>().unwrap()
        );
    }
}
