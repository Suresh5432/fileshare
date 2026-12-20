//! The free plan's server allowances, checked against the documented limits:
//! 2 GB per mailbox share, a 5 GB mailbox, 7-day expiry, 10 recipients per share,
//! and 3 active share links of up to 2 GB. What has expired or was withdrawn no
//! longer counts, and a lapsed paid plan falls back to these limits. Needs
//! TEST_DATABASE_URL; see `accounts_auth.rs`.

use axum::Router;
use axum::http::{Method, StatusCode};
use crypto::chain::verify_chain;
use crypto::keys::DeviceKeys;
use proto::{CipherId, ShareHeader, ShareKind};
use serde_json::{Value, json};
use sharely_server::accounts::hex;
use sharely_server::{AppState, router};
use sqlx::PgPool;

mod common;
use common::*;

const GIB: u64 = 1024 * 1024 * 1024;
const DAY: i64 = 24 * 60 * 60;
// 600,000 chunks of 4 KiB hold up to 2.47 GB of ciphertext and stay under the
// server's chunk-count limit, so a share is judged by the limit under test.
const BIG_CHUNK: u32 = 4096;
const BIG_CHUNKS: u32 = 600_000;

struct Account {
    keys: DeviceKeys,
    user_id: String,
    token: String,
}

async fn account(app: &Router) -> Account {
    let keys = DeviceKeys::generate();
    let chain = new_account(app, &keys).await;
    let user_id = hex(&verify_chain(&chain).unwrap().user_id);
    let token = login(app, &keys).await.1.unwrap();
    Account {
        keys,
        user_id,
        token,
    }
}

fn header(sender: &DeviceKeys, recipients: &[DeviceKeys]) -> ShareHeader {
    let mut header = ShareHeader {
        id: crypto::random_key()[..16].try_into().unwrap(),
        kind: ShareKind::File,
        manifest: "film.mp4".into(),
        cipher: CipherId::ChaCha20Poly1305,
        chunk_size: BIG_CHUNK,
        chunk_count: BIG_CHUNKS,
        sender: [0; 16],
        recipients: Vec::new(),
        created_at: 1,
        expires_at: 0,
        signature: Vec::new(),
    };
    let recipients: Vec<_> = recipients.iter().map(|keys| keys.public()).collect();
    sharely_core::envelope::seal_header(&mut header, sender, &recipients, &crypto::random_key())
        .unwrap();
    header
}

async fn share(
    app: &Router,
    from: &Account,
    header: &ShareHeader,
    size_bytes: u64,
    expires_days: Option<u32>,
) -> (StatusCode, Value) {
    let mut body = json!({
        "header": hex(&proto::encode(header).unwrap()),
        "size_bytes": size_bytes,
    });
    if let Some(days) = expires_days {
        body["expires_days"] = json!(days);
    }
    call(
        app,
        Method::PUT,
        &format!("/v1/mailbox/shares/{}", hex(&header.id)),
        Some(&from.token),
        Some(body),
    )
    .await
}

async fn link(app: &Router, from: &Account, expires_days: Option<u32>) -> (StatusCode, Value) {
    let mut body = json!({ "size_bytes": 10, "chunk_size": 1024, "chunk_count": 1, "cipher": 1 });
    if let Some(days) = expires_days {
        body["expires_days"] = json!(days);
    }
    call(
        app,
        Method::POST,
        "/v1/links",
        Some(&from.token),
        Some(body),
    )
    .await
}

/// Seconds from now until the row expires.
async fn expires_in(pool: &PgPool, table: &str, column: &str, id: &str) -> i64 {
    sqlx::query_scalar(&format!(
        "SELECT EXTRACT(EPOCH FROM expires_at - now())::BIGINT FROM {table} WHERE {column} = $1"
    ))
    .bind(sharely_server::accounts::unhex(id).unwrap())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn expire(pool: &PgPool, table: &str, column: &str, id: &str) {
    sqlx::query(&format!(
        "UPDATE {table} SET expires_at = now() - interval '1 second' WHERE {column} = $1"
    ))
    .bind(sharely_server::accounts::unhex(id).unwrap())
    .execute(pool)
    .await
    .unwrap();
}

fn about(seconds: i64, days: i64) -> bool {
    (days * DAY - 120..=days * DAY).contains(&seconds)
}

#[tokio::test]
async fn mailbox_shares_expire_within_a_week_and_free_the_quota_when_gone() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()));
    let alice = account(&app).await;
    let bob = DeviceKeys::generate();

    // Ten recipients is the limit, not over it.
    let ten: Vec<_> = (0..10).map(|_| DeviceKeys::generate()).collect();
    let small = header(&alice.keys, &ten);
    let (status, body) = share(&app, &alice, &small, 1000, Some(30)).await;
    assert_eq!(status, StatusCode::CREATED, "ten recipients: {body}");
    // Asking for 30 days gets the plan's 7; asking for none gets 7 too; 0 gets 1.
    let id = hex(&small.id);
    assert!(about(
        expires_in(&pool, "mailbox_shares", "share_id", &id).await,
        7
    ));
    let default = header(&alice.keys, std::slice::from_ref(&bob));
    assert_eq!(
        share(&app, &alice, &default, 1000, None).await.0,
        StatusCode::CREATED
    );
    let default_id = hex(&default.id);
    assert!(about(
        expires_in(&pool, "mailbox_shares", "share_id", &default_id).await,
        7
    ));
    let short = header(&alice.keys, std::slice::from_ref(&bob));
    assert_eq!(
        share(&app, &alice, &short, 1000, Some(0)).await.0,
        StatusCode::CREATED
    );
    let short_id = hex(&short.id);
    assert!(about(
        expires_in(&pool, "mailbox_shares", "share_id", &short_id).await,
        1
    ));
    for id in [&id, &default_id, &short_id] {
        let (status, _) = call(
            &app,
            Method::DELETE,
            &format!("/v1/mailbox/shares/{id}"),
            Some(&alice.token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    // Fill the 5 GB mailbox: 2 GB + 2 GB fit, a third 2 GB share does not.
    let first = header(&alice.keys, std::slice::from_ref(&bob));
    let second = header(&alice.keys, std::slice::from_ref(&bob));
    let third = header(&alice.keys, std::slice::from_ref(&bob));
    assert_eq!(
        share(&app, &alice, &first, 2 * GIB, None).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        share(&app, &alice, &second, 2 * GIB, None).await.0,
        StatusCode::CREATED
    );
    let (status, body) = share(&app, &alice, &third, 2 * GIB, None).await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{body}");
    assert_eq!(body["error"], "mailbox quota exceeded");

    // Another account's mailbox is its own.
    let carol = account(&app).await;
    let carols = header(&carol.keys, std::slice::from_ref(&bob));
    assert_eq!(
        share(&app, &carol, &carols, 2 * GIB, None).await.0,
        StatusCode::CREATED
    );

    // An expired share stops counting before retention removes it.
    expire(&pool, "mailbox_shares", "share_id", &hex(&first.id)).await;
    assert_eq!(
        share(&app, &alice, &third, 2 * GIB, None).await.0,
        StatusCode::CREATED
    );
    let fourth = header(&alice.keys, std::slice::from_ref(&bob));
    assert_eq!(
        share(&app, &alice, &fourth, 2 * GIB, None).await.0,
        StatusCode::PAYMENT_REQUIRED
    );
    // So does a share its sender withdraws.
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/mailbox/shares/{}", hex(&second.id)),
        Some(&alice.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        share(&app, &alice, &fourth, 2 * GIB, None).await.0,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn share_links_expire_within_a_week_and_only_live_ones_count() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()).with_blob_store(common::blob_store()));
    let alice = account(&app).await;

    let (status, first) = link(&app, &alice, Some(30)).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let first = first["link_id"].as_str().unwrap().to_owned();
    assert!(about(
        expires_in(&pool, "link_shares", "link_id", &first).await,
        7
    ));
    let (_, second) = link(&app, &alice, Some(0)).await;
    let second = second["link_id"].as_str().unwrap().to_owned();
    assert!(about(
        expires_in(&pool, "link_shares", "link_id", &second).await,
        1
    ));
    assert_eq!(link(&app, &alice, None).await.0, StatusCode::CREATED);
    let (status, body) = link(&app, &alice, None).await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{body}");
    assert_eq!(body["error"], "active link limit reached for this plan");

    // An expired link stops counting, and stops being listed.
    expire(&pool, "link_shares", "link_id", &first).await;
    let (_, listed) = call(&app, Method::GET, "/v1/links", Some(&alice.token), None).await;
    assert_eq!(listed.as_array().unwrap().len(), 2);
    assert_eq!(link(&app, &alice, None).await.0, StatusCode::CREATED);
    assert_eq!(
        link(&app, &alice, None).await.0,
        StatusCode::PAYMENT_REQUIRED
    );
    // Deleting one makes room.
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/links/{second}"),
        Some(&alice.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(link(&app, &alice, None).await.0, StatusCode::CREATED);

    // Another account has its own three.
    let bob = account(&app).await;
    for _ in 0..3 {
        assert_eq!(link(&app, &bob, None).await.0, StatusCode::CREATED);
    }
}

#[tokio::test]
async fn a_lapsed_paid_plan_falls_back_to_the_free_limits() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()).with_blob_store(common::blob_store()));
    let alice = account(&app).await;
    sqlx::query(
        "INSERT INTO billing_entitlements (user_id, plan_id, valid_until)
         VALUES ($1, 'paid', now() - interval '1 hour')",
    )
    .bind(&alice.user_id)
    .execute(&pool)
    .await
    .unwrap();

    let (_, entitlement) = call(
        &app,
        Method::GET,
        "/billing/entitlement",
        Some(&alice.token),
        None,
    )
    .await;
    assert_eq!(entitlement["plan_id"], "free");
    for _ in 0..3 {
        assert_eq!(link(&app, &alice, None).await.0, StatusCode::CREATED);
    }
    assert_eq!(
        link(&app, &alice, None).await.0,
        StatusCode::PAYMENT_REQUIRED
    );
    let bob = DeviceKeys::generate();
    let big = header(&alice.keys, std::slice::from_ref(&bob));
    assert_eq!(
        share(&app, &alice, &big, 2 * GIB + 1, None).await.0,
        StatusCode::BAD_REQUEST
    );

    // Renewed: the paid plan's limits apply again.
    sqlx::query("UPDATE billing_entitlements SET valid_until = NULL WHERE user_id = $1")
        .bind(&alice.user_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(link(&app, &alice, None).await.0, StatusCode::CREATED);
    assert_eq!(
        share(&app, &alice, &big, 2 * GIB + 1, Some(30)).await.0,
        StatusCode::CREATED
    );
    assert!(about(
        expires_in(&pool, "mailbox_shares", "share_id", &hex(&big.id)).await,
        30
    ));
}
