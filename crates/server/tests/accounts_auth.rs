//! Account, device-auth and authorization tests against a real PostgreSQL.
//!
//! Set TEST_DATABASE_URL (for example
//! postgres://sharely:sharely@127.0.0.1:55432/sharely) to run them; without it they
//! print a note and pass, so `cargo test` works on machines with no database.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use crypto::chain::{append, device_record, genesis, possession_proof, verify_chain};
use crypto::keys::{DeviceKeys, SignContext};
use proto::{ChainEntry, ChainOp};
use serde_json::{Value, json};
use sharely_server::accounts::{auth_message, hex, unhex};
use sharely_server::payments::{PaymentConfig, sign_webhook};
use sharely_server::{AppState, migrate, router};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

async fn app() -> Option<Router> {
    app_with(PaymentConfig::default()).await
}

async fn app_with(payments: PaymentConfig) -> Option<Router> {
    let Ok(url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL not set; skipping database integration test");
        return None;
    };
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&url)
        .await
        .expect("connect to TEST_DATABASE_URL");
    migrate(&pool).await.expect("migrations apply");
    Some(router(AppState::new(pool).with_payments(payments)))
}

async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let request = match body {
        Some(body) => request
            .header("content-type", "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

fn chain_json(chain: &[ChainEntry]) -> Value {
    json!({ "chain": chain.iter().map(|e| hex(&proto::encode(e).unwrap())).collect::<Vec<_>>() })
}

async fn login(app: &Router, keys: &DeviceKeys) -> (StatusCode, Option<String>) {
    let device_id = keys.public().device_id();
    let (status, challenge) = call(
        app,
        Method::POST,
        "/v1/auth/challenge",
        None,
        Some(json!({ "device_id": hex(&device_id) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let nonce = unhex(challenge["nonce"].as_str().unwrap()).unwrap();
    let signature = keys.sign(
        SignContext::AuthChallenge,
        &auth_message(&nonce, &device_id),
    );
    let (status, token) = call(
        app,
        Method::POST,
        "/v1/auth/token",
        None,
        Some(json!({
            "device_id": hex(&device_id),
            "nonce": hex(&nonce),
            "signature": hex(&signature),
        })),
    )
    .await;
    (status, token["token"].as_str().map(str::to_owned))
}

/// Creates an account with one device and returns its chain.
async fn new_account(app: &Router, keys: &DeviceKeys) -> Vec<ChainEntry> {
    let chain = vec![genesis(keys, "phone", 1).unwrap()];
    let (status, body) = call(
        app,
        Method::POST,
        "/v1/accounts",
        None,
        Some(chain_json(&chain)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        body["user_id"].as_str().unwrap(),
        hex(&verify_chain(&chain).unwrap().user_id)
    );
    chain
}

#[tokio::test]
async fn account_creation_login_and_token_rules() {
    let Some(app) = app().await else { return };
    let phone = DeviceKeys::generate();
    let chain = new_account(&app, &phone).await;

    // The same account cannot be created twice.
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/accounts",
        None,
        Some(chain_json(&chain)),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // A tampered chain is refused.
    let mut forged = chain.clone();
    forged[0].created_at += 1;
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/accounts",
        None,
        Some(chain_json(&forged)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, token) = login(&app, &phone).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(token.unwrap().len(), 64);

    // A device that is not enrolled cannot log in, even with a valid signature.
    let stranger = DeviceKeys::generate();
    assert_eq!(login(&app, &stranger).await.0, StatusCode::UNAUTHORIZED);

    // A signature by the wrong key fails, and the challenge is spent either way.
    let device_id = phone.public().device_id();
    let (_, challenge) = call(
        &app,
        Method::POST,
        "/v1/auth/challenge",
        None,
        Some(json!({ "device_id": hex(&device_id) })),
    )
    .await;
    let nonce = unhex(challenge["nonce"].as_str().unwrap()).unwrap();
    let bad = stranger.sign(
        SignContext::AuthChallenge,
        &auth_message(&nonce, &device_id),
    );
    let good = phone.sign(
        SignContext::AuthChallenge,
        &auth_message(&nonce, &device_id),
    );
    for signature in [bad, good] {
        let (status, _) = call(
            &app,
            Method::POST,
            "/v1/auth/token",
            None,
            Some(json!({ "device_id": hex(&device_id), "nonce": hex(&nonce), "signature": hex(&signature) })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    // Requests without or with a made-up token are rejected.
    let me = hex(&device_id);
    let presence = json!({ "endpoints": ["192.0.2.1:7000"] });
    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/presence/{me}"),
        None,
        Some(presence.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let fake = hex(&[7u8; 32]);
    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/presence/{me}"),
        Some(&fake),
        Some(presence),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn devices_act_only_as_themselves_and_accounts_own_their_shares() {
    let Some(app) = app().await else { return };
    let alice = DeviceKeys::generate();
    let bob = DeviceKeys::generate();
    new_account(&app, &alice).await;
    new_account(&app, &bob).await;
    let alice_token = login(&app, &alice).await.1.unwrap();
    let bob_token = login(&app, &bob).await.1.unwrap();
    let alice_id = hex(&alice.public().device_id());
    let bob_id = hex(&bob.public().device_id());
    let presence = json!({ "endpoints": ["192.0.2.1:7000"] });

    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/presence/{alice_id}"),
        Some(&alice_token),
        Some(presence.clone()),
    )
    .await;
    assert!(status.is_success(), "{status}");
    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/presence/{alice_id}"),
        Some(&bob_token),
        Some(presence),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Signals carry the authenticated sender, and only the recipient reads them.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/v1/signals/{alice_id}"),
        Some(&bob_token),
        Some(json!({ "sender_device_id": alice_id, "kind": "offer", "payload": {"x": 1} })),
    )
    .await;
    assert!(status.is_success(), "{status}");
    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/v1/signals/{alice_id}"),
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, signals) = call(
        &app,
        Method::GET,
        &format!("/v1/signals/{alice_id}"),
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        signals[0]["sender_device_id"],
        json!(bob_id),
        "sender is not spoofable"
    );

    // Mailbox shares belong to the creating account.
    let share = hex(&crypto::random_key()[..16]);
    let (status, record) = call(
        &app,
        Method::PUT,
        &format!("/v1/mailbox/shares/{share}"),
        Some(&alice_token),
        Some(json!({ "owner_id": "someone-else", "size_bytes": 10 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{record}");
    assert_ne!(record["owner_id"], json!("someone-else"));
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/mailbox/shares/{share}"),
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/mailbox/shares/{share}"),
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn chain_updates_extend_only_and_revocation_ends_sessions() {
    let Some(app) = app().await else { return };
    let phone = DeviceKeys::generate();
    let laptop = DeviceKeys::generate();
    let mut chain = new_account(&app, &phone).await;
    let user_id = verify_chain(&chain).unwrap().user_id;
    let path = format!("/v1/accounts/{}/chain", hex(&user_id));

    let device = device_record(&laptop, "laptop");
    let possession = possession_proof(&laptop, &user_id, &device).unwrap();
    chain.push(append(&chain, &phone, ChainOp::Add { device, possession }, 2).unwrap());
    let (status, body) = call(&app, Method::PUT, &path, None, Some(chain_json(&chain))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["active_devices"], json!(2));

    let laptop_token = login(&app, &laptop).await.1.unwrap();
    let laptop_id = hex(&laptop.public().device_id());
    let presence = json!({ "endpoints": ["192.0.2.2:7000"] });
    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/presence/{laptop_id}"),
        Some(&laptop_token),
        Some(presence.clone()),
    )
    .await;
    assert!(status.is_success());

    let before_revoke = chain.clone();
    chain.push(
        append(
            &chain,
            &phone,
            ChainOp::Revoke {
                device_id: laptop.public().device_id(),
            },
            3,
        )
        .unwrap(),
    );
    let (status, _) = call(&app, Method::PUT, &path, None, Some(chain_json(&chain))).await;
    assert_eq!(status, StatusCode::OK);

    // The revoked laptop's live token stops working, and it cannot log in again.
    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/presence/{laptop_id}"),
        Some(&laptop_token),
        Some(presence),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(login(&app, &laptop).await.0, StatusCode::UNAUTHORIZED);

    // Rolling the account back to before the revoke is refused.
    let (status, _) = call(
        &app,
        Method::PUT,
        &path,
        None,
        Some(chain_json(&before_revoke)),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Anyone can read the chain, and it verifies.
    let (status, body) = call(&app, Method::GET, &path, None, None).await;
    assert_eq!(status, StatusCode::OK);
    let fetched: Vec<ChainEntry> = body["chain"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| proto::decode(&unhex(entry.as_str().unwrap()).unwrap()).unwrap())
        .collect();
    assert_eq!(fetched, chain);
}

async fn raw(app: &Router, uri: &str, signature: Option<&str>, body: &str) -> StatusCode {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(signature) = signature {
        request = request.header("sharely-signature", signature);
    }
    let request = request.body(Body::from(body.to_owned())).unwrap();
    app.clone().oneshot(request).await.unwrap().status()
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[tokio::test]
async fn payments_fail_closed_and_only_signed_webhooks_change_plans() {
    let secret = vec![42u8; 32];
    let Some(app) = app_with(PaymentConfig {
        checkout_webhook_secret: Some(secret.clone()),
        sandbox: false,
    })
    .await
    else {
        return;
    };
    let phone = DeviceKeys::generate();
    let chain = new_account(&app, &phone).await;
    let user_id = hex(&verify_chain(&chain).unwrap().user_id);
    let token = login(&app, &phone).await.1.unwrap();

    // A client-submitted token cannot buy a plan while store verification is missing.
    let (status, _) = call(
        &app,
        Method::POST,
        "/billing/purchases",
        Some(&token),
        Some(json!({ "provider": "play", "token": "any-token-at-all" })),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);

    let event = json!({
        "event_id": format!("evt-{user_id}"),
        "type": "renew",
        "user_id": user_id,
        "provider_ref": format!("sub-{user_id}"),
    })
    .to_string();

    // Unsigned, wrongly signed and unconfigured-provider webhooks are refused.
    assert_eq!(
        raw(&app, "/webhooks/checkout", None, &event).await,
        StatusCode::UNAUTHORIZED
    );
    let forged = sign_webhook(&[1u8; 32], event.as_bytes(), unix_now());
    assert_eq!(
        raw(&app, "/webhooks/checkout", Some(&forged), &event).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        raw(&app, "/webhooks/storekit", None, &event).await,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let (_, entitlement) = call(
        &app,
        Method::GET,
        "/billing/entitlement",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(entitlement["plan_id"], json!("free"), "{entitlement}");

    // A correctly signed event upgrades the account, once.
    let signed = sign_webhook(&secret, event.as_bytes(), unix_now());
    assert_eq!(
        raw(&app, "/webhooks/checkout", Some(&signed), &event).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        raw(&app, "/webhooks/checkout", Some(&signed), &event).await,
        StatusCode::ACCEPTED
    );
    let (_, entitlement) = call(
        &app,
        Method::GET,
        "/billing/entitlement",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(entitlement["plan_id"], json!("paid"), "{entitlement}");
}

#[tokio::test]
async fn a_server_without_payment_settings_refuses_every_webhook() {
    let Some(app) = app().await else { return };
    let event = json!({ "event_id": "x", "type": "renew", "user_id": "u", "provider_ref": "r" })
        .to_string();
    for provider in ["checkout", "storekit", "play"] {
        assert_eq!(
            raw(&app, &format!("/webhooks/{provider}"), None, &event).await,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
}
