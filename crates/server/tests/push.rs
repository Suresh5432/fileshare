//! The FCM and APNs sender against mock providers that check its signed tokens.
//! Needs no database.

use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, Version},
    routing::post,
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sharely_server::push::{ApnsConfig, FcmConfig, HttpPushSender, PushConfig};
use sharely_server::workers::{PushError, PushSender};

const FCM_KEY: &str = include_str!("fixtures/push-test-fcm.pem");
const FCM_PUBLIC: &str = include_str!("fixtures/push-test-fcm.pub.pem");
const APNS_KEY: &str = include_str!("fixtures/push-test-apns.p8");
const APNS_PUBLIC: &str = include_str!("fixtures/push-test-apns.pub.pem");

#[derive(Default)]
struct Seen {
    token_requests: u32,
    fcm_messages: Vec<Value>,
    apns_tokens: Vec<String>,
    apns_bodies: Vec<Value>,
    apns_versions: Vec<Version>,
}

type Shared = Arc<Mutex<Seen>>;

/// Split a JWT and check its signature with `verify`; returns header and claims.
fn open_jwt(jwt: &str, verify: impl Fn(&[u8], &[u8]) -> bool) -> Option<(Value, Value)> {
    let mut parts = jwt.split('.');
    let (header, claims, signature) = (parts.next()?, parts.next()?, parts.next()?);
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    if !verify(format!("{header}.{claims}").as_bytes(), &signature) {
        return None;
    }
    let decode = |part: &str| serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).ok()?).ok();
    Some((decode(header)?, decode(claims)?))
}

fn rsa_verify(message: &[u8], signature: &[u8]) -> bool {
    use rsa::pkcs8::DecodePublicKey;
    use rsa::signature::Verifier;
    let key = rsa::RsaPublicKey::from_public_key_pem(FCM_PUBLIC).unwrap();
    let key = rsa::pkcs1v15::VerifyingKey::<rsa::sha2::Sha256>::new(key);
    rsa::pkcs1v15::Signature::try_from(signature)
        .is_ok_and(|signature| key.verify(message, &signature).is_ok())
}

fn p256_verify(message: &[u8], signature: &[u8]) -> bool {
    use p256::ecdsa::signature::Verifier;
    use p256::pkcs8::DecodePublicKey;
    let key = p256::ecdsa::VerifyingKey::from_public_key_pem(APNS_PUBLIC).unwrap();
    p256::ecdsa::Signature::from_slice(signature)
        .is_ok_and(|signature| key.verify(message, &signature).is_ok())
}

async fn issue_token(State(seen): State<Shared>, body: String) -> (StatusCode, Json<Value>) {
    let assertion = body
        .split('&')
        .find_map(|pair| pair.strip_prefix("assertion="))
        .unwrap_or_default();
    let grant = body.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer");
    let Some((header, claims)) = open_jwt(assertion, rsa_verify) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "bad assertion" })),
        );
    };
    if !grant
        || header["alg"] != "RS256"
        || claims["iss"] != "push@demo.iam.gserviceaccount.com"
        || claims["scope"] != "https://www.googleapis.com/auth/firebase.messaging"
        || !claims["aud"]
            .as_str()
            .is_some_and(|aud| aud.ends_with("/token"))
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "bad claims" })),
        );
    }
    seen.lock().unwrap().token_requests += 1;
    (
        StatusCode::OK,
        Json(json!({ "access_token": "access-1", "expires_in": 3600, "token_type": "Bearer" })),
    )
}

async fn fcm_send(
    State(seen): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer access-1") {
        return (StatusCode::UNAUTHORIZED, Json(json!({})));
    }
    let token = body["message"]["token"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    seen.lock().unwrap().fcm_messages.push(body);
    match token.as_str() {
        "gone-token" => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": { "status": "NOT_FOUND" } })),
        ),
        "bad-token" => (
            StatusCode::BAD_REQUEST,
            Json(
                json!({ "error": { "message": "The registration token is not a valid FCM registration token" } }),
            ),
        ),
        "busy-token" => (StatusCode::SERVICE_UNAVAILABLE, Json(json!({}))),
        _ => (
            StatusCode::OK,
            Json(json!({ "name": "projects/demo/messages/1" })),
        ),
    }
}

async fn apns_send(
    State(seen): State<Shared>,
    Path(device_token): Path<String>,
    version: Version,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
    };
    let jwt = header("authorization")
        .strip_prefix("bearer ")
        .unwrap_or_default()
        .to_owned();
    let Some((jwt_header, claims)) = open_jwt(&jwt, p256_verify) else {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "reason": "InvalidProviderToken" })),
        );
    };
    if jwt_header["alg"] != "ES256"
        || jwt_header["kid"] != "KEY1234567"
        || claims["iss"] != "TEAM123456"
        || header("apns-topic") != "dev.sharely.app"
        || header("apns-push-type") != "background"
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "reason": "BadRequest" })),
        );
    }
    {
        let mut seen = seen.lock().unwrap();
        seen.apns_tokens.push(jwt);
        seen.apns_bodies
            .push(serde_json::from_slice(&body).unwrap_or_default());
        seen.apns_versions.push(version);
    }
    match device_token.as_str() {
        "dead" => (StatusCode::GONE, Json(json!({ "reason": "Unregistered" }))),
        "0bad" => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "reason": "BadDeviceToken" })),
        ),
        _ => (StatusCode::OK, Json(json!({}))),
    }
}

async fn mock() -> (String, Shared) {
    let seen = Shared::default();
    let app = Router::new()
        .route("/token", post(issue_token))
        .route("/v1/projects/demo/messages:send", post(fcm_send))
        .route("/3/device/{token}", post(apns_send))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{address}"), seen)
}

fn sender(base: &str) -> HttpPushSender {
    let service_account = json!({
        "type": "service_account",
        "project_id": "demo",
        "client_email": "push@demo.iam.gserviceaccount.com",
        "private_key": FCM_KEY,
        "token_uri": format!("{base}/token"),
    });
    let mut fcm = FcmConfig::from_service_account(&service_account.to_string()).unwrap();
    fcm.endpoint = base.into();
    HttpPushSender::new(PushConfig {
        fcm: Some(fcm),
        apns: Some(ApnsConfig {
            key_pem: APNS_KEY.into(),
            key_id: "KEY1234567".into(),
            team_id: "TEAM123456".into(),
            topic: "dev.sharely.app".into(),
            endpoint: base.into(),
        }),
    })
    .unwrap()
}

#[tokio::test]
async fn pushes_reach_fcm_and_apns_with_signed_tokens() {
    let (base, seen) = mock().await;
    let sender = sender(&base);
    let payload = json!({ "kind": "mailbox_share", "share_id": "ab12", "count": 2 });

    // FCM: one access token serves both sends; data values become strings.
    sender.send("fcm", "phone-token", &payload).await.unwrap();
    sender.send("fcm", "tablet-token", &payload).await.unwrap();
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.token_requests, 1);
        assert_eq!(seen.fcm_messages.len(), 2);
        let message = &seen.fcm_messages[0]["message"];
        assert_eq!(message["token"], "phone-token");
        assert_eq!(
            message["data"],
            json!({ "kind": "mailbox_share", "share_id": "ab12", "count": "2" })
        );
        assert_eq!(message["android"]["priority"], "high");
    }
    // Background sync shows nothing, so it does not ask for high priority.
    let quiet = json!({ "kind": "sync_doc", "doc_id": "cd34" });
    sender.send("fcm", "phone-token", &quiet).await.unwrap();
    assert_eq!(
        seen.lock().unwrap().fcm_messages[2]["message"]["android"]["priority"],
        "normal"
    );
    // Unregistered and malformed tokens are dropped; outages are retried.
    assert_eq!(
        sender.send("fcm", "gone-token", &payload).await,
        Err(PushError::InvalidToken)
    );
    assert_eq!(
        sender.send("fcm", "bad-token", &payload).await,
        Err(PushError::InvalidToken)
    );
    assert!(matches!(
        sender.send("fcm", "busy-token", &payload).await,
        Err(PushError::Temporary(_))
    ));

    // APNs: an ES256 provider token over HTTP/2, reused across sends, and a
    // background push carrying the payload.
    sender.send("apns", "a1b2c3", &payload).await.unwrap();
    sender.send("apns", "d4e5f6", &payload).await.unwrap();
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.apns_tokens.len(), 2);
        assert_eq!(seen.apns_tokens[0], seen.apns_tokens[1]);
        assert!(
            seen.apns_versions
                .iter()
                .all(|version| *version == Version::HTTP_2)
        );
        assert_eq!(
            seen.apns_bodies[0],
            json!({ "aps": { "content-available": 1 }, "kind": "mailbox_share", "share_id": "ab12", "count": 2 })
        );
    }
    assert_eq!(
        sender.send("apns", "dead", &payload).await,
        Err(PushError::InvalidToken)
    );
    assert_eq!(
        sender.send("apns", "0bad", &payload).await,
        Err(PushError::InvalidToken)
    );
    // A token that cannot be an APNs token never reaches the URL.
    let before = seen.lock().unwrap().apns_tokens.len();
    assert_eq!(
        sender.send("apns", "../../v1/x", &payload).await,
        Err(PushError::InvalidToken)
    );
    assert_eq!(seen.lock().unwrap().apns_tokens.len(), before);
}

#[test]
fn a_sender_needs_a_provider_and_valid_keys() {
    assert!(HttpPushSender::new(PushConfig::default()).is_err());
    let mut fcm = FcmConfig::from_service_account(
        &json!({
            "project_id": "demo",
            "client_email": "push@demo.iam.gserviceaccount.com",
            "private_key": APNS_KEY,
            "token_uri": "https://oauth2.example/token",
        })
        .to_string(),
    )
    .unwrap();
    fcm.endpoint = "https://fcm.example".into();
    // An EC key is not an RSA service-account key.
    assert!(
        HttpPushSender::new(PushConfig {
            fcm: Some(fcm),
            apns: None
        })
        .is_err()
    );
    assert!(FcmConfig::from_service_account("{}").is_err());
}
