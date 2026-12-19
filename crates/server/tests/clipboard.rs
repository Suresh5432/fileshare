//! Clipboard sync against a real PostgreSQL. Needs TEST_DATABASE_URL.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode};
use crypto::chain::{append, device_record, possession_proof, verify_chain};
use crypto::keys::DeviceKeys;
use proto::{ChainEntry, ChainOp, ClipboardItem, ShareKind};
use sharely_core::ShareEngine;
use sharely_server::accounts::hex;
use sharely_server::{AppState, router};
use std::time::{Duration, Instant};
use tower::ServiceExt;
use zeroize::Zeroizing;

mod common;
use common::*;

struct Device {
    engine: ShareEngine,
    keys: DeviceKeys,
    token: String,
}

fn local(name: &str) -> (ShareEngine, DeviceKeys) {
    let path = std::env::temp_dir().join(format!(
        "sharely-server-clip-{name}-{}.sqlite",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let engine = ShareEngine::open(&path).unwrap();
    let keys = engine
        .load_or_create_identity(
            name,
            |seed| Ok(seed.to_vec()),
            |sealed| Ok(Zeroizing::new(sealed.to_vec())),
        )
        .unwrap()
        .keys;
    engine.set_clipboard_sync(true).unwrap();
    (engine, keys)
}

fn add(chain: &mut Vec<ChainEntry>, signer: &DeviceKeys, new: &DeviceKeys, name: &str) {
    let user_id = verify_chain(chain).unwrap().user_id;
    let device = device_record(new, name);
    let possession = possession_proof(new, &user_id, &device).unwrap();
    chain.push(append(chain, signer, ChainOp::Add { device, possession }, 2).unwrap());
}

/// One account whose devices all know its chain and are logged in.
async fn account(app: &Router, names: &[&str]) -> Vec<Device> {
    let locals: Vec<_> = names.iter().map(|name| local(name)).collect();
    let mut chain = new_account(app, &locals[0].1).await;
    for (_, keys) in &locals[1..] {
        add(&mut chain, &locals[0].1, keys, "device");
    }
    let path = format!(
        "/v1/accounts/{}/chain",
        hex(&verify_chain(&chain).unwrap().user_id)
    );
    let (status, body) = call(app, Method::PUT, &path, None, Some(chain_json(&chain))).await;
    assert!(status.is_success(), "{body}");
    let mut devices = Vec::new();
    for (engine, keys) in locals {
        engine.set_own_chain(&keys, &chain).unwrap();
        let token = login(app, &keys).await.1.unwrap();
        devices.push(Device {
            engine,
            keys,
            token,
        });
    }
    devices
}

async fn post(app: &Router, token: &str, item: Vec<u8>) -> (StatusCode, i64) {
    let (status, body) = call_bytes(app, Method::POST, "/v1/clipboard", Some(token), item).await;
    let seq = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|value| value["seq"].as_i64())
        .unwrap_or_default();
    (status, seq)
}

async fn poll(app: &Router, token: &str, after: u64, wait: u64) -> Option<(u64, Vec<u8>)> {
    let request = Request::get(format!("/v1/clipboard?after={after}&wait={wait}"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    if response.status() == StatusCode::NO_CONTENT {
        return None;
    }
    assert_eq!(response.status(), StatusCode::OK);
    let seq = response.headers()["sharely-clipboard-seq"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let item = to_bytes(response.into_body(), 4 << 20)
        .await
        .unwrap()
        .to_vec();
    Some((seq, item))
}

#[tokio::test]
async fn a_copy_reaches_the_other_devices_and_the_newest_wins() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()));
    let devices = account(&app, &["laptop", "phone", "tablet"]).await;
    let [laptop, phone, tablet] = &devices[..] else {
        unreachable!()
    };

    // The phone waits; the laptop copies; the phone has it well within 2 s.
    let waiting = {
        let (app, token) = (app.clone(), phone.token.clone());
        tokio::spawn(async move {
            let started = Instant::now();
            (poll(&app, &token, 0, 10).await, started.elapsed())
        })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    let item = laptop
        .engine
        .seal_clip(&laptop.keys, "text/plain", b"hello from the laptop")
        .unwrap();
    let (status, first_seq) = post(&app, &laptop.token, item).await;
    assert_eq!(status, StatusCode::CREATED);
    let (delivered, elapsed) = waiting.await.unwrap();
    let (seq, item) = delivered.expect("long poll returns the item");
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
    assert_eq!(seq as i64, first_seq);
    let clip = phone
        .engine
        .accept_clip(&phone.keys, seq, &item)
        .unwrap()
        .unwrap();
    assert_eq!(clip.data.as_slice(), b"hello from the laptop");

    // A newer copy replaces it; a device that missed both gets only the newest.
    let item = phone
        .engine
        .seal_clip(&phone.keys, "text/plain", b"newer")
        .unwrap();
    let (_, second_seq) = post(&app, &phone.token, item).await;
    assert!(second_seq > first_seq);
    let (seq, item) = poll(&app, &tablet.token, 0, 0).await.unwrap();
    assert_eq!(seq as i64, second_seq);
    let clip = tablet
        .engine
        .accept_clip(&tablet.keys, seq, &item)
        .unwrap()
        .unwrap();
    assert_eq!(clip.data.as_slice(), b"newer");
    // Nothing newer for the tablet now, and the phone does not get its own copy.
    assert!(poll(&app, &tablet.token, seq, 0).await.is_none());
    assert!(
        poll(&app, &phone.token, first_seq as u64, 0)
            .await
            .is_none()
    );
    let stored: i64 =
        sqlx::query_scalar("SELECT count(*) FROM clipboard_items WHERE sender_device = ANY($1)")
            .bind(vec![
                laptop.keys.public().device_id().to_vec(),
                phone.keys.public().device_id().to_vec(),
            ])
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored, 1, "only the newest item is kept");
    let pushes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM push_notifications WHERE kind = 'clipboard' AND device_id = $1",
    )
    .bind(tablet.keys.public().device_id().to_vec())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pushes, 2);

    // Expired items are not delivered and are cleaned up.
    sqlx::query(
        "UPDATE clipboard_items SET expires_at = now() - interval '1 second' WHERE seq = $1",
    )
    .bind(second_seq)
    .execute(&pool)
    .await
    .unwrap();
    assert!(poll(&app, &laptop.token, 0, 0).await.is_none());
    assert!(
        sharely_server::workers::run_retention(&pool)
            .await
            .unwrap()
            .clipboard_items
            >= 1
    );

    // Clearing removes the item.
    let item = laptop
        .engine
        .seal_clip(&laptop.keys, "text/plain", b"gone")
        .unwrap();
    post(&app, &laptop.token, item).await;
    assert!(poll(&app, &tablet.token, 0, 0).await.is_some());
    let (status, _) = call(
        &app,
        Method::DELETE,
        "/v1/clipboard",
        Some(&tablet.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(poll(&app, &tablet.token, 0, 0).await.is_none());
}

#[tokio::test]
async fn items_go_only_to_the_senders_own_devices() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool));
    let ours = account(&app, &["laptop-b", "phone-b"]).await;
    let theirs = account(&app, &["stranger-b", "other-b"]).await;
    let [laptop, phone] = &ours[..] else {
        unreachable!()
    };
    let stranger = &theirs[0];

    // A stranger cannot address an item to our phone.
    let mut forged: ClipboardItem = proto::decode(
        &stranger
            .engine
            .seal_clip(&stranger.keys, "text/plain", b"hi")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(forged.header.kind, ShareKind::Clipboard);
    let phone_keys = phone.keys.public();
    sharely_core::envelope::seal_header(
        &mut forged.header,
        &stranger.keys,
        &[phone_keys],
        &crypto::random_key(),
    )
    .unwrap();
    let (status, _) = post(&app, &stranger.token, proto::encode(&forged).unwrap()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Our laptop's item cannot be posted under the phone's session, or altered.
    let item = laptop
        .engine
        .seal_clip(&laptop.keys, "text/plain", b"mine")
        .unwrap();
    assert_eq!(
        post(&app, &phone.token, item.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let mut altered: ClipboardItem = proto::decode(&item).unwrap();
    altered.header.expires_at += 1;
    assert_eq!(
        post(&app, &laptop.token, proto::encode(&altered).unwrap())
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        post(&app, &laptop.token, vec![1, 2, 3]).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        post(
            &app,
            &laptop.token,
            vec![0; sharely_server::clipboard::MAX_ITEM_BYTES + 1]
        )
        .await
        .0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(
        post(&app, "nope", item.clone()).await.0,
        StatusCode::UNAUTHORIZED
    );

    // The stranger's devices never see our items.
    assert_eq!(post(&app, &laptop.token, item).await.0, StatusCode::CREATED);
    assert!(poll(&app, &stranger.token, 0, 0).await.is_none());
    assert!(poll(&app, &theirs[1].token, 0, 0).await.is_none());
    assert!(poll(&app, &phone.token, 0, 0).await.is_some());
}
