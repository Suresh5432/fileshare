//! Account deletion against a real PostgreSQL (set TEST_DATABASE_URL to run it).

use axum::http::{Method, StatusCode};
use crypto::chain::verify_chain;
use crypto::keys::{DeviceKeys, SignContext};
use serde_json::json;
use sharely_server::accounts::{account_deletion_message, hex, unhex};
use sharely_server::{AppState, router};
use sqlx::PgPool;

mod common;
use common::*;

async fn challenge(app: &axum::Router, keys: &DeviceKeys) -> Vec<u8> {
    let (status, body) = call(
        app,
        Method::POST,
        "/v1/auth/challenge",
        None,
        Some(json!({ "device_id": hex(&keys.public().device_id()) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    unhex(body["nonce"].as_str().unwrap()).unwrap()
}

/// Rows the server holds for one account, table by table.
async fn rows(pool: &PgPool, user: &[u8; 32], device: &[u8; 16]) -> Vec<(&'static str, i64)> {
    let user_hex = hex(user);
    let device_hex = hex(device);
    let mut counts = Vec::new();
    for (table, query, by) in [
        (
            "accounts",
            "SELECT count(*) FROM accounts WHERE user_id = $1",
            0,
        ),
        (
            "logins",
            "SELECT count(*) FROM logins WHERE user_id = $1",
            0,
        ),
        (
            "devices",
            "SELECT count(*) FROM devices WHERE user_id = $1",
            0,
        ),
        (
            "clipboard",
            "SELECT count(*) FROM clipboard_items WHERE user_id = $1",
            0,
        ),
        (
            "sync",
            "SELECT count(*) FROM sync_ops WHERE user_id = $1",
            0,
        ),
        (
            "tokens",
            "SELECT count(*) FROM auth_tokens WHERE device_id = $1",
            1,
        ),
        (
            "challenges",
            "SELECT count(*) FROM auth_challenges WHERE device_id = $1",
            1,
        ),
        (
            "push",
            "SELECT count(*) FROM push_notifications WHERE device_id = $1",
            1,
        ),
        (
            "received",
            "SELECT count(*) FROM mailbox_recipients WHERE device_id = $1",
            1,
        ),
        (
            "shares",
            "SELECT count(*) FROM mailbox_shares WHERE owner_id = $1",
            2,
        ),
        (
            "plan",
            "SELECT count(*) FROM billing_entitlements WHERE user_id = $1",
            2,
        ),
        (
            "presence",
            "SELECT count(*) FROM relay_presence WHERE device_id = $1",
            3,
        ),
    ] {
        let query = sqlx::query_scalar::<_, i64>(query);
        let query = match by {
            0 => query.bind(user.as_slice()),
            1 => query.bind(device.as_slice()),
            2 => query.bind(user_hex.as_str()),
            _ => query.bind(device_hex.as_str()),
        };
        counts.push((table, query.fetch_one(pool).await.unwrap()));
    }
    counts
}

/// Store something in every table that holds account data.
async fn fill(pool: &PgPool, user: &[u8; 32], device: &[u8; 16], other_device: &[u8; 16]) {
    let user_hex = hex(user);
    let own_share = crypto::random_key();
    let incoming_only = crypto::random_key();
    let incoming_shared = crypto::random_key();
    for (share, owner) in [
        (own_share, user_hex.clone()),
        (incoming_only, "someone-else".to_owned()),
        (incoming_shared, "someone-else".to_owned()),
    ] {
        sqlx::query(
            "INSERT INTO mailbox_shares
               (share_id, owner_id, owner_device, header, chunk_count, size_bytes, expires_at)
             VALUES ($1, $2, $3, '\\x00', 0, 0, now() + interval '1 day')",
        )
        .bind(share.as_slice())
        .bind(owner)
        .bind(device.as_slice())
        .execute(pool)
        .await
        .unwrap();
    }
    for (share, recipient) in [
        (incoming_only, device),
        (incoming_shared, device),
        (incoming_shared, other_device),
    ] {
        sqlx::query("INSERT INTO mailbox_recipients (share_id, device_id) VALUES ($1, $2)")
            .bind(share.as_slice())
            .bind(recipient.as_slice())
            .execute(pool)
            .await
            .unwrap();
    }
    for statement in [
        "INSERT INTO clipboard_items (user_id, sender_device, recipients, item, expires_at)
         VALUES ($1, $2, ARRAY[$2], '\\x00', now() + interval '1 hour')",
        "INSERT INTO sync_ops (user_id, doc_id, sender_device, op) VALUES ($1, $2, $2, '\\x00')",
        "INSERT INTO logins (user_id, username, vault_id, password_proof, password_lock,
                             recovery_proof, recovery_lock, sealed_key, key_device, contact, salt)
         VALUES ($1, left(encode($2, 'hex'), 30), $2, sha256('a'), 'x', sha256('b'), 'x', 'x', $2,
                 encode($2, 'hex') || '@example.com', $2)",
    ] {
        sqlx::query(statement)
            .bind(user.as_slice())
            .bind(device.as_slice())
            .execute(pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO push_notifications (device_id, kind, payload) VALUES ($1, 'x', '{}')")
        .bind(device.as_slice())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO billing_entitlements (user_id, plan_id) VALUES ($1, 'paid')")
        .bind(user_hex.as_str())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO relay_presence (device_id, expires_at) VALUES ($1, now() + interval '1 hour')",
    )
    .bind(hex(device))
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn deleting_an_account_needs_a_signed_challenge_and_removes_its_data() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()).with_blob_store(common::blob_store()));
    let alice = DeviceKeys::generate();
    let bob = DeviceKeys::generate();
    let alice_user = verify_chain(&new_account(&app, &alice).await)
        .unwrap()
        .user_id;
    let bob_user = verify_chain(&new_account(&app, &bob).await)
        .unwrap()
        .user_id;
    let alice_device = alice.public().device_id();
    let bob_device = bob.public().device_id();
    let alice_token = login(&app, &alice).await.1.unwrap();
    let bob_token = login(&app, &bob).await.1.unwrap();
    fill(&pool, &alice_user, &alice_device, &bob_device).await;
    fill(&pool, &bob_user, &bob_device, &alice_device).await;
    let uri = format!("/v1/accounts/{}/delete", hex(&alice_user));
    let confirm = |nonce: &[u8], keys: &DeviceKeys, user: &[u8; 32]| {
        json!({
            "nonce": hex(nonce),
            "signature": hex(&keys.sign(
                SignContext::AccountDeletion,
                &account_deletion_message(user, nonce),
            )),
        })
    };

    // A token alone, or a signature made for sign-in, is not enough.
    let nonce = challenge(&app, &alice).await;
    let sign_in_signature = alice.sign(
        SignContext::AuthChallenge,
        &account_deletion_message(&alice_user, &nonce),
    );
    let (status, _) = call(
        &app,
        Method::POST,
        &uri,
        Some(&alice_token),
        Some(json!({ "nonce": hex(&nonce), "signature": hex(&sign_in_signature) })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // That challenge is used up, even with a good signature now.
    let (status, _) = call(
        &app,
        Method::POST,
        &uri,
        Some(&alice_token),
        Some(confirm(&nonce, &alice, &alice_user)),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Bob cannot delete Alice's account, even with his own confirmation.
    let nonce = challenge(&app, &bob).await;
    let (status, _) = call(
        &app,
        Method::POST,
        &uri,
        Some(&bob_token),
        Some(confirm(&nonce, &bob, &alice_user)),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // No token at all.
    let nonce = challenge(&app, &alice).await;
    let (status, _) = call(
        &app,
        Method::POST,
        &uri,
        None,
        Some(confirm(&nonce, &alice, &alice_user)),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(
        rows(&pool, &alice_user, &alice_device)
            .await
            .iter()
            .all(|(_, count)| *count > 0)
    );

    // Confirmed: everything for Alice goes, and nothing of Bob's.
    let bob_before = rows(&pool, &bob_user, &bob_device).await;
    let (status, _) = call(
        &app,
        Method::POST,
        &uri,
        Some(&alice_token),
        Some(confirm(&nonce, &alice, &alice_user)),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for (table, count) in rows(&pool, &alice_user, &alice_device).await {
        assert_eq!(count, 0, "{table} still holds Alice's data");
    }
    assert_eq!(rows(&pool, &bob_user, &bob_device).await, bob_before);
    // The share someone sent only to Alice is gone; one also sent to Bob stays.
    let others: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mailbox_shares s JOIN mailbox_recipients r USING (share_id)
         WHERE s.owner_id = 'someone-else' AND r.device_id = $1",
    )
    .bind(bob_device.as_slice())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(others >= 1);
    let orphaned: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mailbox_shares s WHERE s.owner_id = 'someone-else'
           AND NOT EXISTS (SELECT 1 FROM mailbox_recipients r WHERE r.share_id = s.share_id)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(orphaned, 0);

    // Alice's token no longer works, and her chain is gone.
    let (status, _) = call(
        &app,
        Method::GET,
        "/v1/mailbox/inbox",
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/v1/accounts/{}/chain", hex(&alice_user)),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
