//! Per-client request rate limits.
//!
//! Each client address gets two token buckets: a strict one for the endpoints
//! that create accounts or issue sign-in tokens, and a generous one for
//! everything else, sized so a large download through 4 MiB chunks is not
//! slowed. IPv6 clients are grouped by /64, since one host usually holds a whole
//! /64. Behind a reverse proxy the client address comes from the last
//! `X-Forwarded-For` entry, which only that proxy can have written; enable it
//! only when the server is reachable through the proxy alone.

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
        }
    }
}

impl RateLimits {
    /// The defaults, unless `SHARELY_RATE_LIMITS=off`. `SHARELY_TRUST_PROXY=1`
    /// reads client addresses from `X-Forwarded-For`.
    pub fn from_env() -> Option<Self> {
        if std::env::var("SHARELY_RATE_LIMITS").is_ok_and(|value| value == "off") {
            return None;
        }
        Some(Self {
            trust_forwarded_for: std::env::var("SHARELY_TRUST_PROXY")
                .is_ok_and(|value| value == "1"),
            ..Self::default()
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Class {
    SignIn,
    General,
}

struct Tokens {
    available: f64,
    updated: Instant,
}

/// Shared limiter state; cheap to clone.
#[derive(Clone)]
pub struct RateLimiter {
    limits: Arc<RateLimits>,
    buckets: Arc<Mutex<HashMap<(IpAddr, Class), Tokens>>>,
}

/// Forget clients idle this long; their buckets would be full again anyway.
const IDLE: Duration = Duration::from_secs(600);
/// Look for idle clients once the table is this large.
const PRUNE_AT: usize = 50_000;

impl RateLimiter {
    pub fn new(limits: RateLimits) -> Self {
        Self {
            limits: Arc::new(limits),
            buckets: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Take one token, or say how long until one is available.
    fn take(&self, client: IpAddr, class: Class, now: Instant) -> Result<(), Duration> {
        let bucket = match class {
            Class::SignIn => self.limits.sign_in,
            Class::General => self.limits.general,
        };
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
        || path.starts_with("/v1/auth/");
    if sign_in {
        Class::SignIn
    } else {
        Class::General
    }
}

pub(crate) async fn limit(
    State(limiter): State<Option<RateLimiter>>,
    request: Request<Body>,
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
    match limiter.take(client_key(client), class_of(&request), Instant::now()) {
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
