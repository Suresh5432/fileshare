//! Rate limits through the router. No database is needed: refused requests never
//! reach a handler, and the allowed ones fail their own input checks first.

use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode, header},
};
use sharely_server::{
    AppState,
    ratelimit::{Bucket, RateLimits},
    router,
};
use std::{net::SocketAddr, time::Duration};
use tower::ServiceExt;

fn app(trust_forwarded_for: bool) -> axum::Router {
    let pool = sqlx::PgPool::connect_lazy("postgres://nobody@127.0.0.1:1/none").unwrap();
    router(AppState::new(pool).with_rate_limits(RateLimits {
        sign_in: Bucket {
            burst: 3,
            per_second: 0.01,
        },
        trust_forwarded_for,
        ..RateLimits::default()
    }))
}

fn challenge(from: &str, forwarded_for: Option<&str>) -> Request<Body> {
    let mut request = Request::post("/v1/auth/challenge")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    if let Some(value) = forwarded_for {
        request
            .headers_mut()
            .insert("x-forwarded-for", value.parse().unwrap());
    }
    request
        .extensions_mut()
        .insert(ConnectInfo(from.parse::<SocketAddr>().unwrap()));
    request
}

#[tokio::test]
async fn sign_in_is_limited_per_client() {
    let app = app(false);
    for _ in 0..3 {
        let response = app
            .clone()
            .oneshot(challenge("203.0.113.5:4000", None))
            .await
            .unwrap();
        assert_ne!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    }
    let refused = app
        .clone()
        .oneshot(challenge("203.0.113.5:4001", None))
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    let wait: u64 = refused.headers()[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(wait >= 1);

    // Another client still gets through, and a forwarded address is ignored
    // unless the proxy is trusted.
    let other = app
        .clone()
        .oneshot(challenge("203.0.113.6:4000", None))
        .await
        .unwrap();
    assert_ne!(other.status(), StatusCode::TOO_MANY_REQUESTS);
    let spoofed = app
        .clone()
        .oneshot(challenge("203.0.113.5:4002", Some("198.51.100.1")))
        .await
        .unwrap();
    assert_eq!(spoofed.status(), StatusCode::TOO_MANY_REQUESTS);

    // Health checks are never limited.
    let mut health = Request::get("/healthz").body(Body::empty()).unwrap();
    health.extensions_mut().insert(ConnectInfo(
        "203.0.113.5:4003".parse::<SocketAddr>().unwrap(),
    ));
    assert_eq!(app.oneshot(health).await.unwrap().status(), StatusCode::OK);
}

#[tokio::test]
async fn behind_a_trusted_proxy_the_last_forwarded_address_counts() {
    let app = app(true);
    let proxy = "10.0.0.2:5000";
    for _ in 0..3 {
        // A client can prepend anything; only the proxy's last entry is used.
        let response = app
            .clone()
            .oneshot(challenge(proxy, Some("1.2.3.4, 198.51.100.9")))
            .await
            .unwrap();
        assert_ne!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    }
    let refused = app
        .clone()
        .oneshot(challenge(proxy, Some("5.6.7.8, 198.51.100.9")))
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    // Another client behind the same proxy has its own bucket.
    let other = app
        .oneshot(challenge(proxy, Some("198.51.100.10")))
        .await
        .unwrap();
    assert_ne!(other.status(), StatusCode::TOO_MANY_REQUESTS);
}

mod common;

fn shared_app(pool: sqlx::PgPool, sign_in_burst: u32, general_burst: u32) -> axum::Router {
    shared_app_with(pool, sign_in_burst, general_burst, RateLimits::default())
}

fn shared_app_with(
    pool: sqlx::PgPool,
    sign_in_burst: u32,
    general_burst: u32,
    limits: RateLimits,
) -> axum::Router {
    router(AppState::new(pool).with_rate_limits(RateLimits {
        sign_in: Bucket {
            burst: sign_in_burst,
            per_second: 0.001,
        },
        general: Bucket {
            burst: general_burst,
            per_second: 0.001,
        },
        shared: true,
        ..limits
    }))
}

/// A client address no earlier run used, since the buckets outlive the test.
fn fresh_client() -> String {
    let bytes = crypto::random_key();
    format!("10.{}.{}.{}:4000", bytes[0], bytes[1], bytes[2])
}

fn inbox(from: &str) -> Request<Body> {
    let mut request = Request::get("/v1/mailbox/inbox")
        .body(Body::empty())
        .unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(from.parse::<SocketAddr>().unwrap()));
    request
}

async fn refused(app: &axum::Router, request: Request<Body>) -> bool {
    app.clone().oneshot(request).await.unwrap().status() == StatusCode::TOO_MANY_REQUESTS
}

#[tokio::test]
async fn instances_share_one_limit() {
    let Some(pool) = common::pool().await else {
        return;
    };
    // Two instances on one database. A slow database must not switch them to
    // their per-process buckets, where each would admit its own burst.
    let patient = || RateLimits {
        shared_timeout: Duration::from_secs(30),
        ..RateLimits::default()
    };
    let first = shared_app_with(pool.clone(), 3, 40, patient());
    let second = shared_app_with(pool.clone(), 3, 40, patient());
    let client = fresh_client();

    // Sign-in is exact: three requests in all, whichever instance serves them.
    assert!(!refused(&first, challenge(&client, None)).await);
    assert!(!refused(&second, challenge(&client, None)).await);
    assert!(!refused(&first, challenge(&client, None)).await);
    assert!(refused(&second, challenge(&client, None)).await);
    let response = first
        .clone()
        .oneshot(challenge(&client, None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(response.headers().contains_key(header::RETRY_AFTER));
    // Another client is unaffected.
    assert!(!refused(&second, challenge(&fresh_client(), None)).await);

    // Other routes lease 2 tokens at a time (40 / 20): across both instances no
    // more than the burst plus one lease per instance gets through.
    let client = fresh_client();
    let mut allowed = 0;
    for round in 0..60 {
        let app = if round % 2 == 0 { &first } else { &second };
        if !refused(app, inbox(&client)).await {
            allowed += 1;
        }
    }
    assert!((40..=42).contains(&allowed), "allowed {allowed}");

    // Concurrent sign-ins on both instances still take exactly the burst.
    let client = fresh_client();
    let mut tasks = Vec::new();
    for n in 0..24 {
        let app = if n % 2 == 0 {
            first.clone()
        } else {
            second.clone()
        };
        let client = client.clone();
        tasks.push(tokio::spawn(async move {
            app.oneshot(challenge(&client, None))
                .await
                .unwrap()
                .status()
                != StatusCode::TOO_MANY_REQUESTS
        }));
    }
    let mut allowed = 0;
    for task in tasks {
        allowed += u32::from(task.await.unwrap());
    }
    assert_eq!(allowed, 3);

    // Retention drops buckets only once they are full again.
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM rate_limit_buckets")
        .fetch_one(&pool)
        .await
        .unwrap();
    sharely_server::workers::run_retention(&pool).await.unwrap();
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM rate_limit_buckets")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(after >= 4 && after <= before, "{before} -> {after}");
}

#[tokio::test]
async fn without_the_database_each_instance_still_limits() {
    let pool = sqlx::PgPool::connect_lazy("postgres://nobody@127.0.0.1:1/none").unwrap();
    let app = shared_app(pool, 2, 600);
    assert!(!refused(&app, challenge("203.0.113.40:1", None)).await);
    assert!(!refused(&app, challenge("203.0.113.40:2", None)).await);
    assert!(refused(&app, challenge("203.0.113.40:3", None)).await);
}
