//! Mailbox, signed chunk URLs, push and retention against a real PostgreSQL.
//! Needs TEST_DATABASE_URL; see `accounts_auth.rs`.

use axum::http::{Method, StatusCode};
use crypto::keys::DeviceKeys;
use proto::{CipherId, ShareHeader, ShareKind};
use serde_json::{Value, json};
use sharely_server::accounts::hex;
use sharely_server::workers::{self, PushError, PushSender};
use sharely_server::{AppState, router};
use std::sync::Mutex;

mod common;
use common::*;

const CHUNK: u32 = 1024;

fn sealed_header(sender: &DeviceKeys, recipients: &[&DeviceKeys], chunks: u32) -> ShareHeader {
    sized_header(sender, recipients, chunks, CHUNK)
}

fn sized_header(
    sender: &DeviceKeys,
    recipients: &[&DeviceKeys],
    chunks: u32,
    chunk_size: u32,
) -> ShareHeader {
    let mut header = ShareHeader {
        id: crypto::random_key()[..16].try_into().unwrap(),
        kind: ShareKind::File,
        manifest: "holiday.jpg".into(),
        cipher: CipherId::ChaCha20Poly1305,
        chunk_size,
        chunk_count: chunks,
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

fn create_body(header: &ShareHeader, size_bytes: u64) -> Value {
    json!({ "header": hex(&proto::encode(header).unwrap()), "size_bytes": size_bytes })
}

struct Recorder(Mutex<Vec<(String, String, Value)>>);

impl PushSender for Recorder {
    async fn send(&self, platform: &str, token: &str, payload: &Value) -> Result<(), PushError> {
        self.0
            .lock()
            .unwrap()
            .push((platform.into(), token.into(), payload.clone()));
        if token == "dead-token" {
            return Err(PushError::InvalidToken);
        }
        Ok(())
    }
}

#[tokio::test]
async fn a_share_travels_from_sender_to_recipient_and_is_then_deleted() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()).with_blob_store(common::blob_store()));
    let alice = DeviceKeys::generate();
    let bob = DeviceKeys::generate();
    let carol = DeviceKeys::generate();
    for keys in [&alice, &bob, &carol] {
        new_account(&app, keys).await;
    }
    let alice_token = login(&app, &alice).await.1.unwrap();
    let bob_token = login(&app, &bob).await.1.unwrap();
    let carol_token = login(&app, &carol).await.1.unwrap();

    let header = sealed_header(&alice, &[&bob], 3);
    let share = hex(&header.id);
    let path = format!("/v1/mailbox/shares/{share}");
    let size = u64::from(3 * (CHUNK + 16));

    // Only the signing device may create the share, under its own id, unaltered.
    let (status, _) = call(
        &app,
        Method::PUT,
        &path,
        Some(&bob_token),
        Some(create_body(&header, size)),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let other = format!("/v1/mailbox/shares/{}", hex(&[9u8; 16]));
    let (status, _) = call(
        &app,
        Method::PUT,
        &other,
        Some(&alice_token),
        Some(create_body(&header, size)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut tampered = header.clone();
    tampered.manifest = "other.jpg".into();
    let (status, body) = call(
        &app,
        Method::PUT,
        &path,
        Some(&alice_token),
        Some(create_body(&tampered, size)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = call(
        &app,
        Method::PUT,
        &path,
        Some(&alice_token),
        Some(create_body(&header, size * 10)),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "size larger than the header allows"
    );

    let (status, record) = call(
        &app,
        Method::PUT,
        &path,
        Some(&alice_token),
        Some(create_body(&header, size)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{record}");
    assert_eq!(
        record["recipients"][0]["device_id"],
        json!(hex(&bob.public().device_id()))
    );
    assert_eq!(record["completed"], json!(false));

    // Recipients see nothing until the share is complete; strangers never do.
    let (status, _) = call(&app, Method::GET, &path, Some(&bob_token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, inbox) = call(
        &app,
        Method::GET,
        "/v1/mailbox/inbox",
        Some(&bob_token),
        None,
    )
    .await;
    assert!(
        !inbox
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["share_id"] == json!(share))
    );

    // Upload: chunk 0 with the token, chunk 1 through a signed URL.
    let chunk = vec![7u8; (CHUNK + 16) as usize];
    let (status, _) = call_bytes(
        &app,
        Method::PUT,
        &format!("{path}/chunks/0"),
        Some(&alice_token),
        chunk.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call_bytes(
        &app,
        Method::PUT,
        &format!("{path}/chunks/0"),
        Some(&carol_token),
        chunk.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call_bytes(
        &app,
        Method::PUT,
        &format!("{path}/chunks/3"),
        Some(&alice_token),
        chunk.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{path}/chunk-urls"),
        Some(&bob_token),
        Some(json!({"method": "put", "chunks": [1]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "recipient cannot see an incomplete share"
    );
    let (status, urls) = call(
        &app,
        Method::POST,
        &format!("{path}/chunk-urls"),
        Some(&alice_token),
        Some(json!({"method": "put", "chunks": [1]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{urls}");
    let put_url = urls["urls"][0]["url"].as_str().unwrap().to_owned();
    let (status, _) = call_bytes(&app, Method::PUT, &put_url, None, chunk.clone()).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call_bytes(
        &app,
        Method::PUT,
        &put_url.replace("op=put", "op=get"),
        None,
        chunk.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call_bytes(
        &app,
        Method::PUT,
        &put_url.replace("/1?", "/2?"),
        None,
        chunk.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "URL is bound to its chunk");

    // Cannot complete early, nor upload past the declared size.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{path}/complete"),
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call_bytes(
        &app,
        Method::PUT,
        &format!("{path}/chunks/2"),
        Some(&alice_token),
        vec![0; 5000],
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let (status, _) = call_bytes(
        &app,
        Method::PUT,
        &format!("{path}/chunks/2"),
        Some(&alice_token),
        chunk.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, record) = call(
        &app,
        Method::POST,
        &format!("{path}/complete"),
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{record}");
    assert_eq!(record["completed"], json!(true));
    let (status, _) = call_bytes(
        &app,
        Method::PUT,
        &format!("{path}/chunks/2"),
        Some(&alice_token),
        chunk.clone(),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "complete shares are immutable"
    );

    // Bob finds it in his inbox and downloads it both ways.
    let (_, inbox) = call(
        &app,
        Method::GET,
        "/v1/mailbox/inbox",
        Some(&bob_token),
        None,
    )
    .await;
    let entry = inbox
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["share_id"] == json!(share))
        .expect("in inbox")
        .clone();
    assert_eq!(
        entry["sender_device"],
        json!(hex(&alice.public().device_id()))
    );
    let (status, fetched) = call(&app, Method::GET, &path, Some(&bob_token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        fetched["header"],
        json!(hex(&proto::encode(&header).unwrap()))
    );
    let (status, bytes) = call_bytes(
        &app,
        Method::GET,
        &format!("{path}/chunks/0"),
        Some(&bob_token),
        Vec::new(),
    )
    .await;
    assert_eq!((status, bytes.len()), (StatusCode::OK, chunk.len()));
    let (_, urls) = call(
        &app,
        Method::POST,
        &format!("{path}/chunk-urls"),
        Some(&bob_token),
        Some(json!({"method": "get", "chunks": [0, 1, 2]})),
    )
    .await;
    for url in urls["urls"].as_array().unwrap() {
        let (status, bytes) = call_bytes(
            &app,
            Method::GET,
            url["url"].as_str().unwrap(),
            None,
            Vec::new(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(bytes, chunk);
    }
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{path}/chunk-urls"),
        Some(&bob_token),
        Some(json!({"method": "put", "chunks": [0]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "recipients cannot write");
    let (status, _) = call(&app, Method::GET, &path, Some(&carol_token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{path}/downloaded"),
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Push: Bob registers; the worker sends a content-free wake-up.
    let (status, _) = call(
        &app,
        Method::PUT,
        "/v1/push/registration",
        Some(&bob_token),
        Some(json!({"platform": "fcm", "token": format!("tok-{share}")})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let recorder = Recorder(Mutex::new(Vec::new()));
    workers::run_push(&pool, &recorder, 1000).await.unwrap();
    let sent = recorder.0.lock().unwrap().clone();
    let ours: Vec<_> = sent
        .iter()
        .filter(|(_, token, _)| *token == format!("tok-{share}"))
        .collect();
    assert_eq!(ours.len(), 1);
    assert_eq!(
        ours[0].2,
        json!({ "kind": "mailbox_share", "share_id": share }),
        "no file name or sender in the push"
    );
    workers::run_push(&pool, &recorder, 1000).await.unwrap();
    assert_eq!(
        recorder
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, token, _)| *token == format!("tok-{share}"))
            .count(),
        1,
        "delivered once"
    );

    // Signals wake their recipient once, however many are waiting.
    let bob_id = hex(&bob.public().device_id());
    for _ in 0..2 {
        let (status, _) = call(
            &app,
            Method::POST,
            &format!("/v1/signals/{bob_id}"),
            Some(&alice_token),
            Some(json!({ "kind": "sharely.receive", "payload": {} })),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
    }
    let recorder = Recorder(Mutex::new(Vec::new()));
    workers::run_push(&pool, &recorder, 1000).await.unwrap();
    let woken: Vec<_> = recorder
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, token, _)| *token == format!("tok-{share}"))
        .map(|(_, _, payload)| payload.clone())
        .collect();
    assert_eq!(woken, [json!({ "kind": "signal" })]);

    // Once Bob has it, the share is deleted and Alice's quota released.
    let (status, done) = call(
        &app,
        Method::POST,
        &format!("{path}/downloaded"),
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(done["remaining"], json!(0));
    let (status, _) = call(&app, Method::GET, &path, Some(&alice_token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mailbox_chunks WHERE share_id = $1")
        .bind(header.id.as_slice())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn invalid_tokens_drop_registrations_and_retention_removes_expired_shares() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()).with_blob_store(common::blob_store()));
    let alice = DeviceKeys::generate();
    let bob = DeviceKeys::generate();
    new_account(&app, &alice).await;
    new_account(&app, &bob).await;
    let alice_token = login(&app, &alice).await.1.unwrap();
    let bob_token = login(&app, &bob).await.1.unwrap();

    // An empty share completes at once and queues a push for Bob.
    let header = sealed_header(&alice, &[&bob], 0);
    let path = format!("/v1/mailbox/shares/{}", hex(&header.id));
    let (status, _) = call(
        &app,
        Method::PUT,
        &path,
        Some(&alice_token),
        Some(create_body(&header, 0)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    call(
        &app,
        Method::PUT,
        "/v1/push/registration",
        Some(&bob_token),
        Some(json!({"platform": "apns", "token": "dead-token"})),
    )
    .await;
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("{path}/complete"),
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let recorder = Recorder(Mutex::new(Vec::new()));
    workers::run_push(&pool, &recorder, 1000).await.unwrap();
    let registered: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM push_registrations WHERE device_id = $1")
            .bind(bob.public().device_id().as_slice())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(registered, 0, "a rejected token is forgotten");

    // Expire the share and run retention: it and its rows go.
    sqlx::query(
        "UPDATE mailbox_shares SET expires_at = now() - interval '1 second' WHERE share_id = $1",
    )
    .bind(header.id.as_slice())
    .execute(&pool)
    .await
    .unwrap();
    let report = workers::run_retention(&pool).await.unwrap();
    assert!(report.mailbox_shares >= 1);
    let recipients: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM mailbox_recipients WHERE share_id = $1")
            .bind(header.id.as_slice())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(recipients, 0);
    let (_, inbox) = call(
        &app,
        Method::GET,
        "/v1/mailbox/inbox",
        Some(&bob_token),
        None,
    )
    .await;
    assert!(inbox.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn free_mailbox_limits_enforce_size_recipients_quota_and_expiry() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()));
    let alice = DeviceKeys::generate();
    let bob = DeviceKeys::generate();
    new_account(&app, &alice).await;
    new_account(&app, &bob).await;
    let token = login(&app, &alice).await.1.unwrap();

    // Shares of gigabytes in 4 KiB chunks: 600,000 chunks hold up to 2.47 GB of
    // ciphertext and stay under the server's 1,000,000-chunk limit, so each
    // request is refused (or accepted) for the limit it names, not for its
    // chunk count.
    const BIG_CHUNK: u32 = 4096;
    const BIG_CHUNKS: u32 = 600_000;
    const GIB: u64 = 1024 * 1024 * 1024;
    let create = |header: ShareHeader, size_bytes: u64| {
        let app = app.clone();
        let token = token.clone();
        async move {
            call(
                &app,
                Method::PUT,
                &format!("/v1/mailbox/shares/{}", hex(&header.id)),
                Some(&token),
                Some(json!({
                    "header": hex(&proto::encode(&header).unwrap()),
                    "size_bytes": size_bytes,
                    "expires_days": 30
                })),
            )
            .await
        }
    };

    let huge = sized_header(&alice, &[&bob], BIG_CHUNKS, BIG_CHUNK);
    let (status, body) = create(huge, 2 * GIB + 1).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "2 GB share cap: {body}");
    assert_eq!(body["error"], "mailbox share is too large");

    let recipients: Vec<_> = (0..11).map(|_| DeviceKeys::generate()).collect();
    let refs: Vec<_> = recipients.iter().collect();
    let many_header = sealed_header(&alice, &refs, 1);
    let (status, body) = create(many_header, u64::from(CHUNK + 16)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "10 recipient cap: {body}");
    assert_eq!(body["error"], "too many recipients for the plan");

    let first = sized_header(&alice, &[&bob], BIG_CHUNKS, BIG_CHUNK);
    let (status, body) = create(first.clone(), 2 * GIB).await;
    assert_eq!(status, StatusCode::CREATED, "share fits size cap: {body}");
    assert!(body["expires_at"].as_str().is_some());
    let (status, _) = create(first, 2 * GIB).await;
    assert_eq!(status, StatusCode::CONFLICT, "duplicate share id");

    // 2 GB + 2 GB fit the 5 GB quota; a third 2 GB share does not.
    let second = sized_header(&alice, &[&bob], BIG_CHUNKS, BIG_CHUNK);
    let (status, body) = create(second, 2 * GIB).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "second share within quota: {body}"
    );
    let third = sized_header(&alice, &[&bob], BIG_CHUNKS, BIG_CHUNK);
    let (status, body) = create(third, 2 * GIB).await;
    assert_eq!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "5 GB quota cap: {body}"
    );
}
