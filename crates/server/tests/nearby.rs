//! Nearby sharing between browsers, against a real PostgreSQL. Needs TEST_DATABASE_URL.

use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode},
};
use crypto::keys::DeviceKeys;
use serde_json::{Value, json};
use sharely_server::ratelimit::RateLimits;
use sharely_server::{AppState, router};
use std::net::SocketAddr;
use tower::ServiceExt;

mod common;
use common::*;

fn key() -> String {
    format!("04{}", "ab".repeat(64))
}

/// Arrive from `address`, as `body` asks. `forwarded` is what a proxy added.
async fn arrive(
    app: &Router,
    address: &str,
    forwarded: Option<&str>,
    token: Option<&str>,
    mut body: Value,
) -> (StatusCode, Value) {
    body["public_key"] = json!(key());
    let mut request = Request::post("/v1/nearby").header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    if let Some(forwarded) = forwarded {
        request = request.header("x-forwarded-for", forwarded);
    }
    let mut request = request.body(Body::from(body.to_string())).unwrap();
    let address: SocketAddr = address.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(address));
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn here(app: &Router, address: &str, token: Option<&str>, body: Value) -> (String, String) {
    let (status, value) = arrive(app, address, None, token, body).await;
    assert_eq!(status, StatusCode::CREATED, "{value}");
    let text = |name: &str| value[name].as_str().unwrap().to_owned();
    (text("peer_id"), text("token"))
}

async fn news(app: &Router, token: &str, got: Value) -> Value {
    let body = json!({ "version": "", "got": got });
    let (status, value) = call(
        app,
        Method::POST,
        "/v1/nearby/news",
        Some(token),
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    value
}

async fn names(app: &Router, token: &str) -> Vec<String> {
    let value = news(app, token, json!([])).await;
    let mut names: Vec<String> = value["peers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|peer| peer["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

/// An address no other test, or earlier run, uses.
fn address() -> String {
    let [a, b, c, ..] = crypto::random_key();
    format!("10.{a}.{b}.{c}:4000")
}

fn code() -> String {
    const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    crypto::random_key()[..6]
        .iter()
        .map(|byte| LETTERS[usize::from(byte % 32)] as char)
        .collect()
}

#[tokio::test]
async fn only_browsers_on_one_network_or_in_one_room_see_each_other() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool));
    let (home, cafe, room) = (address(), address(), code());
    let on = |name: &str| json!({ "name": name, "network": true });
    let (a, a_token) = here(&app, &home, None, on("a")).await;
    let (b, b_token) = here(&app, &home, None, on("b")).await;
    let (_, stranger) = here(&app, &cafe, None, on("c")).await;
    // In a room only, although on the same network.
    let inside = |name: &str| json!({ "name": name, "room": room });
    let (_, d_token) = here(&app, &home, None, inside("d")).await;
    let (_, e_token) = here(&app, &cafe, None, inside("e")).await;

    assert_eq!(names(&app, &a_token).await, ["b"]);
    assert_eq!(names(&app, &d_token).await, ["e"]);
    assert_eq!(names(&app, &e_token).await, ["d"]);

    // Messages reach only someone in sight, and stay until they are reported as read.
    let say = |token: String, to: String| {
        let app = app.clone();
        async move {
            let body = json!({ "to": to, "body": "sealed" });
            let path = "/v1/nearby/messages";
            call(&app, Method::POST, path, Some(&token), Some(body))
                .await
                .0
        }
    };
    assert_eq!(say(stranger, b.clone()).await, StatusCode::NOT_FOUND);
    assert_eq!(say(d_token, b.clone()).await, StatusCode::NOT_FOUND);
    assert_eq!(say(a_token.clone(), b).await, StatusCode::ACCEPTED);
    let first = news(&app, &b_token, json!([])).await;
    assert_eq!(first["messages"][0]["from"], json!(a));
    assert_eq!(first["messages"][0]["body"], "sealed");
    let again = news(&app, &b_token, json!([])).await;
    assert_eq!(again["messages"], first["messages"]);
    let read = news(&app, &b_token, json!([first["messages"][0]["id"]])).await;
    assert_eq!(read["messages"], json!([]));

    // Who leaves is gone at once, and its token with it.
    let left = call(&app, Method::DELETE, "/v1/nearby", Some(&a_token), None).await;
    assert_eq!(left.0, StatusCode::NO_CONTENT);
    assert_eq!(names(&app, &b_token).await, [""; 0]);
    let gone = call(
        &app,
        Method::POST,
        "/v1/nearby/news",
        Some(&a_token),
        Some(json!({})),
    )
    .await;
    assert_eq!(gone.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_browser_changes_its_room_and_stays_who_it_is() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool));
    let (first, second) = (code(), code());
    let inside = |name: &str, room: &str| json!({ "name": name, "room": room });
    let (a, a_token) = here(&app, &address(), None, inside("a", &first)).await;
    let (_, b_token) = here(&app, &address(), None, inside("b", &second)).await;
    let go = |token: String, room: Value| {
        let app = app.clone();
        async move {
            let path = "/v1/nearby/room";
            call(
                &app,
                Method::POST,
                path,
                Some(&token),
                Some(json!({ "room": room })),
            )
            .await
            .0
        }
    };
    assert_eq!(names(&app, &b_token).await, [""; 0]);
    let status = go(a_token.clone(), json!(second)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let seen = news(&app, &b_token, json!([])).await;
    assert_eq!(seen["peers"][0]["peer_id"], json!(a));
    assert_eq!(seen["peers"][0]["by_code"], json!(true));
    // To no room at all, where only the network or friends would show it.
    assert_eq!(
        go(a_token.clone(), Value::Null).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(names(&app, &b_token).await, [""; 0]);
    let status = go(a_token, json!("not one")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let status = go("0".repeat(64), json!(second)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_waiting_browser_hears_of_an_arrival_at_once() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool));
    let home = address();
    let (_, token) = here(&app, &home, None, json!({ "name": "a", "network": true })).await;
    let version = news(&app, &token, json!([])).await["version"].clone();
    let waiting = tokio::spawn({
        let app = app.clone();
        async move {
            let body = json!({ "version": version });
            call(
                &app,
                Method::POST,
                "/v1/nearby/news",
                Some(&token),
                Some(body),
            )
            .await
            .1
        }
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!waiting.is_finished());
    here(&app, &home, None, json!({ "name": "b", "network": true })).await;
    let heard = tokio::time::timeout(std::time::Duration::from_secs(10), waiting)
        .await
        .expect("the wait ends")
        .unwrap();
    assert_eq!(heard["peers"][0]["name"], "b");
}

#[tokio::test]
async fn contacts_see_each_other_only_when_both_agree() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool));
    let (alice, bob) = (DeviceKeys::generate(), DeviceKeys::generate());
    new_account(&app, &alice).await;
    new_account(&app, &bob).await;
    let alice_token = login(&app, &alice).await.1.unwrap();
    let bob_token = login(&app, &bob).await.1.unwrap();
    let id = |keys: &DeviceKeys| sharely_server::accounts::hex(&keys.public().device_id());
    let knows = |keys: &DeviceKeys| json!({ "name": "x", "known": [id(keys)] });

    let (_, a) = here(&app, &address(), Some(&alice_token), knows(&bob)).await;
    // Someone alice does not know, and bob before he added her.
    here(&app, &address(), Some(&bob_token), json!({ "name": "bob" })).await;
    assert_eq!(names(&app, &a).await, [""; 0]);
    // Without an account nobody is anybody's contact.
    here(&app, &address(), None, knows(&alice)).await;
    assert_eq!(names(&app, &a).await, [""; 0]);

    here(&app, &address(), Some(&bob_token), knows(&alice)).await;
    let seen = news(&app, &a, json!([])).await;
    assert_eq!(seen["peers"].as_array().unwrap().len(), 1);
    assert_eq!(seen["peers"][0]["device_id"], json!(id(&bob)));

    // Strangers on one network do not learn which device it is.
    let home = address();
    let open = json!({ "name": "alice", "network": true });
    here(&app, &home, Some(&alice_token), open.clone()).await;
    let (_, guest) = here(&app, &home, None, open).await;
    let seen = news(&app, &guest, json!([])).await;
    assert_eq!(seen["peers"][0]["name"], "alice");
    assert_eq!(seen["peers"][0]["device_id"], Value::Null);
}

#[tokio::test]
async fn an_untrusted_proxy_puts_nobody_together() {
    let Some(pool) = pool().await else { return };
    let proxy = address();
    let open = |name: &str| json!({ "name": name, "network": true });
    let app = router(AppState::new(pool.clone()));
    let (status, value) = arrive(&app, &proxy, Some("203.0.113.5"), None, open("a")).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(value["network"], false);

    let limits = RateLimits {
        trust_forwarded_for: true,
        ..RateLimits::default()
    };
    let app = router(AppState::new(pool).with_rate_limits(limits));
    let there = address().replace(":4000", "");
    let mut tokens = Vec::new();
    for (name, from) in [("a", there.as_str()), ("b", &there), ("c", "203.0.113.6")] {
        let (_, value) = arrive(&app, &proxy, Some(from), None, open(name)).await;
        assert_eq!(value["network"], true);
        tokens.push(value["token"].as_str().unwrap().to_owned());
    }
    assert_eq!(names(&app, &tokens[0]).await, ["b"]);
}

#[tokio::test]
async fn bad_arrivals_and_messages_are_refused() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()));
    for body in [
        json!({ "name": " " }),
        json!({ "name": "x".repeat(200) }),
        json!({ "name": "a", "room": "abc" }),
        json!({ "name": "a", "known": ["nobody"] }),
    ] {
        let (status, _) = arrive(&app, &address(), None, None, body.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    let bad_token = arrive(&app, &address(), None, Some("00"), json!({ "name": "a" })).await;
    assert_eq!(bad_token.0, StatusCode::UNAUTHORIZED);

    let home = address();
    let open = json!({ "name": "a", "network": true });
    let (_, token) = here(&app, &home, None, open.clone()).await;
    let (to, _) = here(&app, &home, None, open.clone()).await;
    for body in [String::new(), "x".repeat(33 * 1024)] {
        let body = json!({ "to": to, "body": body });
        let sent = call(
            &app,
            Method::POST,
            "/v1/nearby/messages",
            Some(&token),
            Some(body),
        )
        .await;
        assert_eq!(sent.0, StatusCode::BAD_REQUEST);
    }

    let closed = router(AppState::new(pool).without_guest_links());
    let refused = arrive(&closed, &home, None, None, open).await;
    assert_eq!(refused.0, StatusCode::FORBIDDEN);
}
