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
use std::net::SocketAddr;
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
