//! Profiles (ADR 0016) against a real PostgreSQL. Needs TEST_DATABASE_URL.

use axum::http::{Method, StatusCode};
use crypto::keys::DeviceKeys;
use serde_json::{Value, json};
use sharely_server::accounts::hex;

mod common;
use common::*;

#[tokio::test]
async fn a_profile_counts_each_transfer_once_and_can_forget_them() {
    let Some(app) = app().await else { return };
    let (alice, bob) = (DeviceKeys::generate(), DeviceKeys::generate());
    new_account(&app, &alice).await;
    new_account(&app, &bob).await;
    let token = login(&app, &alice).await.1.unwrap();
    let other = login(&app, &bob).await.1.unwrap();
    let ask = |method: Method, path: &str, token: &str, body: Option<Value>| {
        let (app, path, token) = (app.clone(), path.to_owned(), token.to_owned());
        async move { call(&app, method, &path, Some(&token), body).await }
    };
    let get = |path: &'static str| ask(Method::GET, path, &token, None);

    let fresh = get("/v1/profile").await.1;
    assert!((unix_now() - fresh["created_at"].as_i64().unwrap()).abs() < 60);
    assert_eq!(fresh["avatar"], Value::Null);
    assert_eq!(
        fresh["sent"],
        json!({ "files": 0, "size_bytes": 0, "duration_ms": 0 })
    );

    let report = |direction: &str, size: i64, ms: i64| {
        json!({ "transfer_id": hex(&crypto::random_key()[..16]), "direction": direction,
                "size_bytes": size, "duration_ms": ms })
    };
    let first = report("sent", 1000, 200);
    for body in [
        &first,
        &first,
        &report("sent", 500, 100),
        &report("received", 7, 0),
    ] {
        let path = "/v1/profile/history";
        let sent = ask(Method::POST, path, &token, Some(body.clone())).await;
        assert_eq!(sent.0, StatusCode::NO_CONTENT);
    }
    for bad in [
        report("sent", 0, 1),
        report("sent", 1, -1),
        report("lost", 1, 1),
    ] {
        let sent = ask(Method::POST, "/v1/profile/history", &token, Some(bad)).await;
        assert!(sent.0.is_client_error());
    }
    let profile = get("/v1/profile").await.1;
    assert_eq!(
        profile["sent"],
        json!({ "files": 2, "size_bytes": 1500, "duration_ms": 300 })
    );
    assert_eq!(
        profile["received"],
        json!({ "files": 1, "size_bytes": 7, "duration_ms": 0 })
    );
    let sizes = |value: Value| -> Vec<i64> {
        value["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one["size_bytes"].as_i64().unwrap())
            .collect()
    };
    assert_eq!(sizes(get("/v1/profile/history").await.1), [7, 500, 1000]);
    assert_eq!(
        sizes(get("/v1/profile/history?direction=sent").await.1),
        [500, 1000]
    );
    // Nobody else's.
    let theirs = ask(Method::GET, "/v1/profile/history", &other, None)
        .await
        .1;
    assert_eq!(theirs, json!({ "transfers": [], "more": false }));

    let gone = ask(Method::DELETE, "/v1/profile/history", &token, None).await;
    assert_eq!(gone.0, StatusCode::NO_CONTENT);
    assert_eq!(get("/v1/profile").await.1["sent"]["files"], 0);
    assert_eq!(sizes(get("/v1/profile/history").await.1), [0_i64; 0]);
}

#[tokio::test]
async fn a_long_history_comes_in_pages_and_a_picture_must_exist() {
    let Some(app) = app().await else { return };
    let keys = DeviceKeys::generate();
    new_account(&app, &keys).await;
    let token = login(&app, &keys).await.1.unwrap();
    for size in 1..=35 {
        let body = json!({ "transfer_id": hex(&crypto::random_key()[..16]),
            "direction": "sent", "size_bytes": size, "duration_ms": 1 });
        let path = "/v1/profile/history";
        call(&app, Method::POST, path, Some(&token), Some(body)).await;
    }
    let page = |path: String| {
        let (app, token) = (app.clone(), token.clone());
        async move { call(&app, Method::GET, &path, Some(&token), None).await.1 }
    };
    let newest = page("/v1/profile/history".into()).await;
    let shown = newest["transfers"].as_array().unwrap();
    assert_eq!((shown.len(), &newest["more"]), (30, &json!(true)));
    let last = shown[29]["id"].as_i64().unwrap();
    let rest = page(format!("/v1/profile/history?before={last}")).await;
    assert_eq!(rest["transfers"].as_array().unwrap().len(), 5);
    assert_eq!(rest["more"], json!(false));

    for (avatar, status) in [
        (json!(39), StatusCode::NO_CONTENT),
        (json!(40), StatusCode::BAD_REQUEST),
        (json!(-1), StatusCode::BAD_REQUEST),
    ] {
        let body = Some(json!({ "avatar": avatar }));
        let set = call(&app, Method::PUT, "/v1/profile", Some(&token), body).await;
        assert_eq!(set.0, status);
    }
    assert_eq!(page("/v1/profile".into()).await["avatar"], 39);
}
