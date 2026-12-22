//! Paid plans end to end: the billing API and webhooks against mock Stripe,
//! Google Play and App Store servers and a real PostgreSQL.
//!
//! Set TEST_DATABASE_URL to run them; without it they print a note and pass.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, Method, Request, StatusCode},
    routing::{get, post},
};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use crypto::chain::verify_chain;
use crypto::keys::DeviceKeys;
use crypto::keys::SignContext;
use serde_json::{Value, json};
use sharely_server::accounts::{account_deletion_message, hex, unhex};
use sharely_server::payments::appstore::{self, AppStoreConfig};
use sharely_server::payments::google::ServiceAccount;
use sharely_server::payments::lifecycle::{self, SubState, SubscriptionUpdate};
use sharely_server::payments::play::PlayConfig;
use sharely_server::payments::stripe::StripeConfig;
use sharely_server::payments::{self, PaymentConfig, Payments, reconcile, sign_webhook};
use sqlx::PgPool;
use tower::ServiceExt;

mod common;
use common::*;

const GOOGLE_KEY: &str = include_str!("fixtures/push-test-fcm.pem");
const GOOGLE_PUBLIC: &str = include_str!("fixtures/push-test-fcm.pub.pem");
const STRIPE_KEY: &str = "sk_test_mock";
const WEBHOOK_SECRET: &str = "whsec_test_0123456789";
const PRICE: &str = "price_sharely_test_paid";
const PACKAGE: &str = "dev.sharely.android";
const BUNDLE: &str = "dev.sharely.app";
const AUDIENCE: &str = "https://sharely.example/webhooks/play";
const PUSHER: &str = "pubsub@demo.iam.gserviceaccount.com";
const FAR_FUTURE: i64 = 4_000_000_000;

// ---------------------------------------------------------------------------
// Mock providers

#[derive(Default)]
struct Mock {
    stripe_subscriptions: HashMap<String, Value>,
    stripe_charges: HashMap<String, Value>,
    stripe_sessions: Vec<HashMap<String, String>>,
    stripe_portals: Vec<HashMap<String, String>>,
    stripe_canceled: Vec<String>,
    stripe_down: bool,
    play_subscriptions: HashMap<String, Value>,
    play_acknowledged: Vec<String>,
}

type Shared = Arc<Mutex<Mock>>;

fn form(body: &str) -> HashMap<String, String> {
    let decode = |text: &str| {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b'%' => {
                    out.push(u8::from_str_radix(&text[index + 1..index + 3], 16).unwrap());
                    index += 3;
                }
                b'+' => {
                    out.push(b' ');
                    index += 1;
                }
                byte => {
                    out.push(byte);
                    index += 1;
                }
            }
        }
        String::from_utf8(out).unwrap()
    };
    body.split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (decode(name), decode(value)))
        .collect()
}

fn stripe_authorized(headers: &HeaderMap) -> bool {
    headers.get("authorization").and_then(|v| v.to_str().ok())
        == Some(&format!("Bearer {STRIPE_KEY}"))
}

async fn stripe_checkout(
    State(mock): State<Shared>,
    headers: HeaderMap,
    body: String,
) -> (StatusCode, Json<Value>) {
    if !stripe_authorized(&headers) {
        return (StatusCode::UNAUTHORIZED, Json(json!({})));
    }
    mock.lock().unwrap().stripe_sessions.push(form(&body));
    (
        StatusCode::OK,
        Json(json!({ "id": "cs_test_1", "url": "https://checkout.stripe.com/c/pay/cs_test_1" })),
    )
}

async fn stripe_portal(
    State(mock): State<Shared>,
    headers: HeaderMap,
    body: String,
) -> (StatusCode, Json<Value>) {
    if !stripe_authorized(&headers) {
        return (StatusCode::UNAUTHORIZED, Json(json!({})));
    }
    mock.lock().unwrap().stripe_portals.push(form(&body));
    (
        StatusCode::OK,
        Json(json!({ "url": "https://billing.stripe.com/p/session/test_1" })),
    )
}

async fn stripe_subscription(
    State(mock): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    let mock = mock.lock().unwrap();
    if !stripe_authorized(&headers) {
        return (StatusCode::UNAUTHORIZED, Json(json!({})));
    }
    if mock.stripe_down {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({})));
    }
    match mock.stripe_subscriptions.get(&id) {
        Some(subscription) => (StatusCode::OK, Json(subscription.clone())),
        None => (StatusCode::NOT_FOUND, Json(json!({}))),
    }
}

async fn stripe_cancel(
    State(mock): State<Shared>,
    Path(id): Path<String>,
) -> (StatusCode, Json<Value>) {
    let mut mock = mock.lock().unwrap();
    mock.stripe_canceled.push(id.clone());
    match mock.stripe_subscriptions.get_mut(&id) {
        Some(subscription) => {
            subscription["status"] = json!("canceled");
            (StatusCode::OK, Json(subscription.clone()))
        }
        None => (StatusCode::NOT_FOUND, Json(json!({}))),
    }
}

async fn stripe_charge(
    State(mock): State<Shared>,
    Path(id): Path<String>,
) -> (StatusCode, Json<Value>) {
    match mock.lock().unwrap().stripe_charges.get(&id) {
        Some(charge) => (StatusCode::OK, Json(charge.clone())),
        None => (StatusCode::NOT_FOUND, Json(json!({}))),
    }
}

async fn google_token(body: String) -> (StatusCode, Json<Value>) {
    let assertion = body
        .split('&')
        .find_map(|pair| pair.strip_prefix("assertion="))
        .unwrap_or_default();
    let Some(claims) = open_rs256(assertion) else {
        return (StatusCode::UNAUTHORIZED, Json(json!({})));
    };
    if claims["scope"] != "https://www.googleapis.com/auth/androidpublisher" {
        return (StatusCode::BAD_REQUEST, Json(json!({})));
    }
    (
        StatusCode::OK,
        Json(json!({ "access_token": "play-access", "expires_in": 3600 })),
    )
}

fn play_authorized(headers: &HeaderMap) -> bool {
    headers.get("authorization").and_then(|v| v.to_str().ok()) == Some("Bearer play-access")
}

async fn play_subscription(
    State(mock): State<Shared>,
    Path((package, token)): Path<(String, String)>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !play_authorized(&headers) || package != PACKAGE {
        return (StatusCode::UNAUTHORIZED, Json(json!({})));
    }
    match mock.lock().unwrap().play_subscriptions.get(&token) {
        Some(subscription) => (StatusCode::OK, Json(subscription.clone())),
        None => (StatusCode::NOT_FOUND, Json(json!({}))),
    }
}

async fn play_acknowledge(
    State(mock): State<Shared>,
    Path((_package, _product, action)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> StatusCode {
    if !play_authorized(&headers) {
        return StatusCode::UNAUTHORIZED;
    }
    let Some(token) = action.strip_suffix(":acknowledge") else {
        return StatusCode::NOT_FOUND;
    };
    let mut mock = mock.lock().unwrap();
    mock.play_acknowledged.push(token.to_owned());
    if let Some(subscription) = mock.play_subscriptions.get_mut(token) {
        subscription["acknowledgementState"] = json!("ACKNOWLEDGEMENT_STATE_ACKNOWLEDGED");
    }
    StatusCode::OK
}

async fn google_certs() -> Json<Value> {
    use rsa::pkcs8::DecodePublicKey;
    use rsa::traits::PublicKeyParts;
    let key = rsa::RsaPublicKey::from_public_key_pem(GOOGLE_PUBLIC).unwrap();
    Json(json!({
        "keys": [{
            "kty": "RSA",
            "alg": "RS256",
            "kid": "test-kid",
            "n": URL_SAFE_NO_PAD.encode(key.n().to_bytes_be()),
            "e": URL_SAFE_NO_PAD.encode(key.e().to_bytes_be()),
        }]
    }))
}

async fn mock() -> (String, Shared) {
    let state = Shared::default();
    let app = Router::new()
        .route("/v1/checkout/sessions", post(stripe_checkout))
        .route("/v1/billing_portal/sessions", post(stripe_portal))
        .route(
            "/v1/subscriptions/{id}",
            get(stripe_subscription).delete(stripe_cancel),
        )
        .route("/v1/charges/{id}", get(stripe_charge))
        .route("/token", post(google_token))
        .route("/certs", get(google_certs))
        .route(
            "/androidpublisher/v3/applications/{package}/purchases/subscriptionsv2/tokens/{token}",
            get(play_subscription),
        )
        .route(
            "/androidpublisher/v3/applications/{package}/purchases/subscriptions/{product}/tokens/{action}",
            post(play_acknowledge),
        )
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{address}"), state)
}

// ---------------------------------------------------------------------------
// Signing helpers

fn rs256(claims: &Value) -> String {
    use rsa::pkcs8::DecodePrivateKey;
    use rsa::signature::{SignatureEncoding, Signer};
    let key = rsa::RsaPrivateKey::from_pkcs8_pem(GOOGLE_KEY).unwrap();
    let key = rsa::pkcs1v15::SigningKey::<rsa::sha2::Sha256>::new(key);
    let header = json!({ "alg": "RS256", "kid": "test-kid", "typ": "JWT" });
    let input = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    let signature = key.sign(input.as_bytes()).to_vec();
    format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature))
}

fn open_rs256(jwt: &str) -> Option<Value> {
    use rsa::pkcs8::DecodePublicKey;
    use rsa::signature::Verifier;
    let (input, signature) = jwt.rsplit_once('.')?;
    let key = rsa::RsaPublicKey::from_public_key_pem(GOOGLE_PUBLIC).ok()?;
    let key = rsa::pkcs1v15::VerifyingKey::<rsa::sha2::Sha256>::new(key);
    let signature =
        rsa::pkcs1v15::Signature::try_from(URL_SAFE_NO_PAD.decode(signature).ok()?.as_slice())
            .ok()?;
    key.verify(input.as_bytes(), &signature).ok()?;
    let claims = input.split('.').nth(1)?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).ok()?).ok()
}

/// An OIDC token as Pub/Sub would attach to a push.
fn push_token(audience: &str) -> String {
    let now = unix_now();
    rs256(&json!({
        "iss": "https://accounts.google.com",
        "aud": audience,
        "email": PUSHER,
        "email_verified": true,
        "iat": now,
        "exp": now + 3600,
    }))
}

/// A stand-in for Apple's PKI: a P-384 root and intermediate and a P-256
/// signing certificate with Apple's marker extensions.
struct ApplePki {
    root: Vec<u8>,
    intermediate: Vec<u8>,
    leaf: Vec<u8>,
    leaf_key: p256::ecdsa::SigningKey,
}

impl ApplePki {
    fn new(with_markers: bool) -> Self {
        use rcgen::{
            BasicConstraints, CertificateParams, CustomExtension, DnType, IsCa, Issuer, KeyPair,
            PKCS_ECDSA_P256_SHA256, PKCS_ECDSA_P384_SHA384,
        };
        let marker = |oid: &[u64]| CustomExtension::from_oid_content(oid, vec![0x05, 0x00]);
        let root_key = KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap();
        let mut root_params = CertificateParams::new(Vec::<String>::new()).unwrap();
        root_params
            .distinguished_name
            .push(DnType::CommonName, "Test Root CA - G3");
        root_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let root = root_params.self_signed(&root_key).unwrap();

        let intermediate_key = KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap();
        let mut intermediate_params = CertificateParams::new(Vec::<String>::new()).unwrap();
        intermediate_params
            .distinguished_name
            .push(DnType::CommonName, "Test WWDR - G6");
        intermediate_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        if with_markers {
            intermediate_params.custom_extensions =
                vec![marker(&[1, 2, 840, 113635, 100, 6, 2, 1])];
        }
        let root_issuer = Issuer::from_params(&root_params, &root_key);
        let intermediate = intermediate_params
            .signed_by(&intermediate_key, &root_issuer)
            .unwrap();

        let leaf_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
        let mut leaf_params = CertificateParams::new(Vec::<String>::new()).unwrap();
        leaf_params
            .distinguished_name
            .push(DnType::CommonName, "Test StoreKit signing");
        if with_markers {
            leaf_params.custom_extensions = vec![marker(&[1, 2, 840, 113635, 100, 6, 11, 1])];
        }
        let intermediate_issuer = Issuer::from_params(&intermediate_params, &intermediate_key);
        let leaf = leaf_params
            .signed_by(&leaf_key, &intermediate_issuer)
            .unwrap();
        let leaf_key = {
            use p256::pkcs8::DecodePrivateKey;
            p256::ecdsa::SigningKey::from_pkcs8_der(&leaf_key.serialize_der()).unwrap()
        };
        Self {
            root: root.der().to_vec(),
            intermediate: intermediate.der().to_vec(),
            leaf: leaf.der().to_vec(),
            leaf_key,
        }
    }

    fn sign(&self, payload: &Value) -> String {
        use p256::ecdsa::signature::Signer;
        let header = json!({
            "alg": "ES256",
            "x5c": [STANDARD.encode(&self.leaf), STANDARD.encode(&self.intermediate), STANDARD.encode(&self.root)],
        });
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(payload.to_string())
        );
        let signature: p256::ecdsa::Signature = self.leaf_key.sign(input.as_bytes());
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()))
    }
}

// ---------------------------------------------------------------------------
// Configuration and accounts

fn random_id() -> String {
    hex(&crypto::random_key()[..8])
}

fn config(base: &str, apple_root: Option<Vec<u8>>) -> PaymentConfig {
    let service_account = ServiceAccount {
        client_email: "play@demo.iam.gserviceaccount.com".into(),
        private_key: GOOGLE_KEY.into(),
        token_uri: format!("{base}/token"),
    };
    PaymentConfig {
        stripe: Some(StripeConfig {
            secret_key: STRIPE_KEY.into(),
            webhook_secret: WEBHOOK_SECRET.into(),
            price_id: PRICE.into(),
            success_url: "https://sharely.example/l/dashboard?billing=done".into(),
            cancel_url: "https://sharely.example/l/dashboard?billing=cancelled".into(),
            portal_return_url: "https://sharely.example/l/dashboard".into(),
            api_base: base.into(),
        }),
        play: Some(PlayConfig {
            package_name: PACKAGE.into(),
            service_account,
            product_ids: vec!["paid.monthly".into()],
            pubsub_audience: AUDIENCE.into(),
            pubsub_service_account: PUSHER.into(),
            api_base: base.into(),
            certs_url: format!("{base}/certs"),
        }),
        appstore: apple_root.map(|root| AppStoreConfig {
            bundle_id: BUNDLE.into(),
            root_certificates: vec![root],
            product_ids: vec!["paid.monthly".into()],
            allow_sandbox: false,
            app_apple_id: None,
            api_key: None,
            api_base: base.into(),
            sandbox_api_base: base.into(),
        }),
    }
}

struct User {
    id: String,
    token: String,
    keys: DeviceKeys,
}

async fn user(app: &Router) -> User {
    let keys = DeviceKeys::generate();
    let chain = new_account(app, &keys).await;
    User {
        id: hex(&verify_chain(&chain).unwrap().user_id),
        token: login(app, &keys).await.1.unwrap(),
        keys,
    }
}

async fn plan(app: &Router, user: &User) -> String {
    let (status, body) = call(
        app,
        Method::GET,
        "/billing/entitlement",
        Some(&user.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["plan_id"].as_str().unwrap().to_owned()
}

async fn post_raw(app: &Router, uri: &str, headers: &[(&str, &str)], body: &str) -> StatusCode {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("content-type", "application/json");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::from(body.to_owned())).unwrap();
    app.clone().oneshot(request).await.unwrap().status()
}

async fn stripe_event(app: &Router, event: &Value) -> StatusCode {
    let body = event.to_string();
    let signature = sign_webhook(WEBHOOK_SECRET.as_bytes(), body.as_bytes(), unix_now());
    post_raw(
        app,
        "/webhooks/stripe",
        &[("stripe-signature", &signature)],
        &body,
    )
    .await
}

fn stripe_subscription_object(id: &str, customer: &str, user_id: &str, status: &str) -> Value {
    json!({
        "id": id,
        "object": "subscription",
        "customer": customer,
        "status": status,
        "cancel_at_period_end": false,
        "cancel_at": null,
        "metadata": { "sharely_user_id": user_id },
        "items": { "data": [ { "price": { "id": PRICE }, "current_period_end": FAR_FUTURE } ] },
    })
}

// ---------------------------------------------------------------------------
// Tests

#[tokio::test]
async fn a_server_without_providers_refuses_purchases_and_webhooks() {
    let Some(app) = app().await else { return };
    let buyer = user(&app).await;
    for provider in ["stripe", "play", "storekit"] {
        assert_eq!(
            post_raw(&app, &format!("/webhooks/{provider}"), &[], "{}").await,
            StatusCode::SERVICE_UNAVAILABLE,
            "{provider}"
        );
    }
    assert_eq!(
        post_raw(&app, "/webhooks/checkout", &[], "{}").await,
        StatusCode::NOT_FOUND
    );
    for path in ["/billing/checkout-session", "/billing/portal-session"] {
        let (status, _) = call(&app, Method::POST, path, Some(&buyer.token), None).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
    }
    let (status, _) = call(
        &app,
        Method::POST,
        "/billing/purchases",
        Some(&buyer.token),
        Some(json!({ "provider": "play", "token": "any-token-at-all" })),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let (status, options) = call(
        &app,
        Method::GET,
        "/billing/purchase-options",
        Some(&buyer.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        options,
        json!({ "stripe": false, "play": null, "storekit": null })
    );
    assert_eq!(plan(&app, &buyer).await, "free");
}

#[tokio::test]
async fn stripe_checkout_webhooks_portal_and_refunds() {
    let (base, mock) = mock().await;
    let Some((app, _pool)) = app_with_pool(config(&base, None)).await else {
        return;
    };
    let buyer = user(&app).await;

    // The portal needs a Stripe customer, which the account does not have yet.
    let (status, _) = call(
        &app,
        Method::POST,
        "/billing/portal-session",
        Some(&buyer.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Checkout names the account and uses the server's own redirect pages.
    let (status, body) = call(
        &app,
        Method::POST,
        "/billing/checkout-session",
        Some(&buyer.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["url"], "https://checkout.stripe.com/c/pay/cs_test_1");
    {
        let mock = mock.lock().unwrap();
        let session = mock.stripe_sessions.last().unwrap();
        assert_eq!(session["mode"], "subscription");
        assert_eq!(session["line_items[0][price]"], PRICE);
        assert_eq!(session["client_reference_id"], buyer.id);
        assert_eq!(
            session["subscription_data[metadata][sharely_user_id]"],
            buyer.id
        );
        assert_eq!(
            session["success_url"],
            "https://sharely.example/l/dashboard?billing=done"
        );
        assert!(!session.contains_key("customer"));
    }

    let customer = format!("cus_{}", random_id());
    let subscription = format!("sub_{}", random_id());
    mock.lock().unwrap().stripe_subscriptions.insert(
        subscription.clone(),
        stripe_subscription_object(&subscription, &customer, &buyer.id, "active"),
    );
    let completed = json!({
        "id": format!("evt_{}", random_id()),
        "type": "checkout.session.completed",
        "data": { "object": {
            "object": "checkout.session",
            "mode": "subscription",
            "client_reference_id": buyer.id,
            "customer": customer,
            "subscription": subscription,
        } },
    });

    // Unsigned and wrongly signed deliveries change nothing.
    let body = completed.to_string();
    assert_eq!(
        post_raw(&app, "/webhooks/stripe", &[], &body).await,
        StatusCode::UNAUTHORIZED
    );
    let forged = sign_webhook(b"whsec_someone_else", body.as_bytes(), unix_now());
    assert_eq!(
        post_raw(
            &app,
            "/webhooks/stripe",
            &[("stripe-signature", &forged)],
            &body
        )
        .await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(plan(&app, &buyer).await, "free");

    // The signed event upgrades the account; a replay changes nothing more.
    assert_eq!(stripe_event(&app, &completed).await, StatusCode::OK);
    assert_eq!(stripe_event(&app, &completed).await, StatusCode::OK);
    assert_eq!(plan(&app, &buyer).await, "paid");
    let (_, entitlement) = call(
        &app,
        Method::GET,
        "/billing/entitlement",
        Some(&buyer.token),
        None,
    )
    .await;
    assert_eq!(entitlement["valid_until_unix"], json!(FAR_FUTURE));

    // A subscribed account cannot open a second checkout, and gets a portal.
    let (status, _) = call(
        &app,
        Method::POST,
        "/billing/checkout-session",
        Some(&buyer.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, body) = call(
        &app,
        Method::POST,
        "/billing/portal-session",
        Some(&buyer.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        mock.lock().unwrap().stripe_portals.last().unwrap()["customer"],
        customer
    );

    // Events are not trusted for their contents: the subscription is fetched.
    // An event claiming "active" while Stripe says canceled downgrades.
    mock.lock()
        .unwrap()
        .stripe_subscriptions
        .get_mut(&subscription)
        .unwrap()["status"] = json!("canceled");
    let updated = json!({
        "id": format!("evt_{}", random_id()),
        "type": "customer.subscription.updated",
        "data": { "object": stripe_subscription_object(&subscription, &customer, &buyer.id, "active") },
    });
    assert_eq!(stripe_event(&app, &updated).await, StatusCode::OK);
    assert_eq!(plan(&app, &buyer).await, "free");

    // Renewed again, then fully refunded: the plan goes and Stripe stops billing.
    mock.lock()
        .unwrap()
        .stripe_subscriptions
        .get_mut(&subscription)
        .unwrap()["status"] = json!("active");
    let paid = json!({
        "id": format!("evt_{}", random_id()),
        "type": "invoice.paid",
        "data": { "object": { "parent": { "subscription_details": { "subscription": subscription } } } },
    });
    assert_eq!(stripe_event(&app, &paid).await, StatusCode::OK);
    assert_eq!(plan(&app, &buyer).await, "paid");
    let partial = json!({
        "id": format!("evt_{}", random_id()),
        "type": "charge.refunded",
        "data": { "object": { "customer": customer, "refunded": false } },
    });
    assert_eq!(stripe_event(&app, &partial).await, StatusCode::OK);
    assert_eq!(plan(&app, &buyer).await, "paid");
    let refunded = json!({
        "id": format!("evt_{}", random_id()),
        "type": "charge.refunded",
        "data": { "object": { "customer": customer, "refunded": true } },
    });
    assert_eq!(stripe_event(&app, &refunded).await, StatusCode::OK);
    assert_eq!(plan(&app, &buyer).await, "free");
    assert!(mock.lock().unwrap().stripe_canceled.contains(&subscription));

    // A revoked subscription stays revoked whatever Stripe says later.
    mock.lock()
        .unwrap()
        .stripe_subscriptions
        .get_mut(&subscription)
        .unwrap()["status"] = json!("active");
    let late = json!({
        "id": format!("evt_{}", random_id()),
        "type": "customer.subscription.updated",
        "data": { "object": { "id": subscription } },
    });
    assert_eq!(stripe_event(&app, &late).await, StatusCode::OK);
    assert_eq!(plan(&app, &buyer).await, "free");
}

#[tokio::test]
async fn a_stripe_dispute_revokes_and_other_accounts_cannot_claim_a_customer() {
    let (base, mock) = mock().await;
    let Some((app, _pool)) = app_with_pool(config(&base, None)).await else {
        return;
    };
    let buyer = user(&app).await;
    let other = user(&app).await;
    let customer = format!("cus_{}", random_id());
    let subscription = format!("sub_{}", random_id());
    let charge = format!("ch_{}", random_id());
    {
        let mut mock = mock.lock().unwrap();
        mock.stripe_subscriptions.insert(
            subscription.clone(),
            stripe_subscription_object(&subscription, &customer, &buyer.id, "active"),
        );
        mock.stripe_charges.insert(
            charge.clone(),
            json!({ "id": charge, "customer": customer }),
        );
    }
    let created = json!({
        "id": format!("evt_{}", random_id()),
        "type": "customer.subscription.created",
        "data": { "object": { "id": subscription } },
    });
    assert_eq!(stripe_event(&app, &created).await, StatusCode::OK);
    assert_eq!(plan(&app, &buyer).await, "paid");

    // A checkout session naming another account for the same customer is
    // refused (and not retried); the subscription stays with its buyer.
    let hijack = json!({
        "id": format!("evt_{}", random_id()),
        "type": "checkout.session.completed",
        "data": { "object": {
            "mode": "subscription",
            "client_reference_id": other.id,
            "customer": customer,
            "subscription": subscription,
        } },
    });
    assert_eq!(stripe_event(&app, &hijack).await, StatusCode::OK);
    assert_eq!(plan(&app, &other).await, "free");
    assert_eq!(plan(&app, &buyer).await, "paid");

    let dispute = json!({
        "id": format!("evt_{}", random_id()),
        "type": "charge.dispute.created",
        "data": { "object": { "id": "dp_1", "charge": charge } },
    });
    assert_eq!(stripe_event(&app, &dispute).await, StatusCode::OK);
    assert_eq!(plan(&app, &buyer).await, "free");
}

#[tokio::test]
async fn an_update_older_than_the_stored_one_changes_nothing() {
    let (base, _mock) = mock().await;
    let Some((app, pool)) = app_with_pool(config(&base, None)).await else {
        return;
    };
    let buyer = user(&app).await;
    let subscription = format!("sub_{}", random_id());
    let now = unix_now();
    let update = |state: SubState, observed_at: i64| SubscriptionUpdate {
        provider: "stripe",
        provider_ref: subscription.clone(),
        user_id: buyer.id.clone(),
        product_id: PRICE.into(),
        state,
        period_end: Some(FAR_FUTURE),
        auto_renew: Some(true),
        observed_at,
    };

    // A cancellation that has run out, then the renewal from before it, late.
    lifecycle::apply(&pool, &update(SubState::Active, now - 100))
        .await
        .unwrap();
    assert_eq!(plan(&app, &buyer).await, "paid");
    lifecycle::apply(&pool, &update(SubState::Expired, now))
        .await
        .unwrap();
    assert_eq!(plan(&app, &buyer).await, "free");
    lifecycle::apply(&pool, &update(SubState::Active, now - 50))
        .await
        .unwrap();
    assert_eq!(plan(&app, &buyer).await, "free", "stale renewal ignored");

    // The other way round: a late failure cannot take a newer renewal away.
    lifecycle::apply(&pool, &update(SubState::Active, now + 10))
        .await
        .unwrap();
    lifecycle::apply(&pool, &update(SubState::Expired, now + 5))
        .await
        .unwrap();
    assert_eq!(plan(&app, &buyer).await, "paid", "stale expiry ignored");
}

#[tokio::test]
async fn failed_events_and_stale_subscriptions_are_reconciled() {
    let (base, mock) = mock().await;
    let config = config(&base, None);
    let Some((app, pool)) = app_with_pool(config.clone()).await else {
        return;
    };
    let payments = Payments::new(config).unwrap();
    let buyer = user(&app).await;
    let customer = format!("cus_{}", random_id());
    let subscription = format!("sub_{}", random_id());
    {
        let mut mock = mock.lock().unwrap();
        mock.stripe_subscriptions.insert(
            subscription.clone(),
            stripe_subscription_object(&subscription, &customer, &buyer.id, "active"),
        );
        mock.stripe_down = true;
    }
    let event_id = format!("evt_{}", random_id());
    let created = json!({
        "id": event_id,
        "type": "customer.subscription.created",
        "data": { "object": { "id": subscription } },
    });
    // Stripe is unreachable: the event is kept and Stripe is asked to redeliver.
    assert_eq!(stripe_event(&app, &created).await, StatusCode::BAD_GATEWAY);
    assert_eq!(plan(&app, &buyer).await, "free");

    mock.lock().unwrap().stripe_down = false;
    sqlx::query(
        "UPDATE billing_provider_events SET received_at = now() - interval '5 minutes'
         WHERE provider = 'stripe' AND event_id = $1",
    )
    .bind(&event_id)
    .execute(&pool)
    .await
    .unwrap();
    reconcile::run(&pool, &payments, 1000).await.unwrap();
    assert_eq!(plan(&app, &buyer).await, "paid");
    let processed: bool = sqlx::query_scalar(
        "SELECT processed_at IS NOT NULL FROM billing_provider_events
         WHERE provider = 'stripe' AND event_id = $1",
    )
    .bind(&event_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(processed);

    // A cancellation whose webhook never arrived is found by the periodic check.
    mock.lock()
        .unwrap()
        .stripe_subscriptions
        .get_mut(&subscription)
        .unwrap()["status"] = json!("canceled");
    mark_due(&pool, "stripe", &subscription).await;
    reconcile::run(&pool, &payments, 1000).await.unwrap();
    assert_eq!(plan(&app, &buyer).await, "free");
}

async fn mark_due(pool: &PgPool, provider: &str, provider_ref: &str) {
    sqlx::query(
        "UPDATE billing_subscriptions SET last_checked_at = NULL
         WHERE provider = $1 AND provider_ref = $2",
    )
    .bind(provider)
    .bind(provider_ref)
    .execute(pool)
    .await
    .unwrap();
}

fn play_subscription_object(account: &str, state: &str, expiry: &str) -> Value {
    json!({
        "kind": "androidpublisher#subscriptionPurchaseV2",
        "subscriptionState": state,
        "acknowledgementState": "ACKNOWLEDGEMENT_STATE_PENDING",
        "externalAccountIdentifiers": { "obfuscatedExternalAccountId": account },
        "lineItems": [ {
            "productId": "paid.monthly",
            "expiryTime": expiry,
            "autoRenewingPlan": { "autoRenewEnabled": true },
        } ],
    })
}

fn play_push(notification: &Value) -> String {
    json!({
        "message": {
            "data": STANDARD.encode(notification.to_string()),
            "messageId": random_id(),
        },
        "subscription": "projects/demo/subscriptions/play",
    })
    .to_string()
}

#[tokio::test]
async fn play_purchases_are_verified_acknowledged_and_followed() {
    let (base, mock) = mock().await;
    let Some((app, _pool)) = app_with_pool(config(&base, None)).await else {
        return;
    };
    let buyer = user(&app).await;
    let other = user(&app).await;

    let (status, options) = call(
        &app,
        Method::GET,
        "/billing/purchase-options",
        Some(&buyer.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(options["stripe"], true);
    assert_eq!(options["play"]["product_ids"], json!(["paid.monthly"]));
    let account = options["play"]["account_token"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(account, payments::play_account_id(&buyer.id));

    let token = format!("play-token.{}", random_id());
    let foreign = format!("play-token.{}", random_id());
    let unbound = format!("play-token.{}", random_id());
    {
        let mut mock = mock.lock().unwrap();
        mock.play_subscriptions.insert(
            token.clone(),
            play_subscription_object(
                &account,
                "SUBSCRIPTION_STATE_ACTIVE",
                "2096-01-01T00:00:00Z",
            ),
        );
        mock.play_subscriptions.insert(
            foreign.clone(),
            play_subscription_object(
                &payments::play_account_id(&other.id),
                "SUBSCRIPTION_STATE_ACTIVE",
                "2096-01-01T00:00:00Z",
            ),
        );
        let mut no_account =
            play_subscription_object("", "SUBSCRIPTION_STATE_ACTIVE", "2096-01-01T00:00:00Z");
        no_account
            .as_object_mut()
            .unwrap()
            .remove("externalAccountIdentifiers");
        mock.play_subscriptions.insert(unbound.clone(), no_account);
    }
    let submit = |token: String, user: &User| {
        let app = app.clone();
        let bearer = user.token.clone();
        async move {
            call(
                &app,
                Method::POST,
                "/billing/purchases",
                Some(&bearer),
                Some(json!({ "provider": "play", "token": token })),
            )
            .await
        }
    };

    // Unknown, foreign and unbound tokens buy nothing.
    assert_eq!(
        submit("no-such-token".into(), &buyer).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        submit(foreign.clone(), &buyer).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        submit(unbound.clone(), &buyer).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(plan(&app, &buyer).await, "free");

    // The buyer's own token upgrades the account and is acknowledged.
    let (status, entitlement) = submit(token.clone(), &buyer).await;
    assert_eq!(status, StatusCode::OK, "{entitlement}");
    assert_eq!(entitlement["plan_id"], "paid");
    assert!(mock.lock().unwrap().play_acknowledged.contains(&token));
    // Someone else cannot take it over.
    assert_eq!(submit(token.clone(), &other).await.0, StatusCode::FORBIDDEN);
    assert_eq!(plan(&app, &other).await, "free");

    // Notifications need Google's signed token for our audience.
    mock.lock()
        .unwrap()
        .play_subscriptions
        .get_mut(&token)
        .unwrap()["subscriptionState"] = json!("SUBSCRIPTION_STATE_ON_HOLD");
    let changed = json!({
        "version": "1.0",
        "packageName": PACKAGE,
        "eventTimeMillis": "1",
        "subscriptionNotification": { "version": "1.0", "notificationType": 5, "purchaseToken": token, "subscriptionId": "paid.monthly" },
    });
    let push = play_push(&changed);
    assert_eq!(
        post_raw(&app, "/webhooks/play", &[], &push).await,
        StatusCode::UNAUTHORIZED
    );
    let wrong_audience = format!("Bearer {}", push_token("https://elsewhere.example"));
    assert_eq!(
        post_raw(
            &app,
            "/webhooks/play",
            &[("authorization", &wrong_audience)],
            &push
        )
        .await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(plan(&app, &buyer).await, "paid");
    let bearer = format!("Bearer {}", push_token(AUDIENCE));
    assert_eq!(
        post_raw(&app, "/webhooks/play", &[("authorization", &bearer)], &push).await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "free");

    // Recovered, then voided (refunded): the plan goes for good.
    mock.lock()
        .unwrap()
        .play_subscriptions
        .get_mut(&token)
        .unwrap()["subscriptionState"] = json!("SUBSCRIPTION_STATE_ACTIVE");
    let recovered = play_push(&json!({
        "packageName": PACKAGE,
        "subscriptionNotification": { "notificationType": 1, "purchaseToken": token, "subscriptionId": "paid.monthly" },
    }));
    assert_eq!(
        post_raw(
            &app,
            "/webhooks/play",
            &[("authorization", &bearer)],
            &recovered
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "paid");
    let voided = play_push(&json!({
        "packageName": PACKAGE,
        "voidedPurchaseNotification": { "purchaseToken": token, "orderId": "GPA.1", "productType": 1, "refundType": 1 },
    }));
    assert_eq!(
        post_raw(
            &app,
            "/webhooks/play",
            &[("authorization", &bearer)],
            &voided
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "free");
    // Play still reporting the subscription active does not bring it back.
    let again = play_push(&json!({
        "packageName": PACKAGE,
        "subscriptionNotification": { "notificationType": 2, "purchaseToken": token, "subscriptionId": "paid.monthly" },
    }));
    assert_eq!(
        post_raw(
            &app,
            "/webhooks/play",
            &[("authorization", &bearer)],
            &again
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "free");
}

#[tokio::test]
async fn a_play_notification_before_submission_finds_the_account() {
    let (base, mock) = mock().await;
    let Some((app, _pool)) = app_with_pool(config(&base, None)).await else {
        return;
    };
    let buyer = user(&app).await;
    // Asking for the purchase options records the account's Play identity.
    let (_, options) = call(
        &app,
        Method::GET,
        "/billing/purchase-options",
        Some(&buyer.token),
        None,
    )
    .await;
    let account = options["play"]["account_token"].as_str().unwrap();
    let token = format!("play-token.{}", random_id());
    mock.lock().unwrap().play_subscriptions.insert(
        token.clone(),
        play_subscription_object(account, "SUBSCRIPTION_STATE_ACTIVE", "2096-01-01T00:00:00Z"),
    );
    let bearer = format!("Bearer {}", push_token(AUDIENCE));
    let purchased = play_push(&json!({
        "packageName": PACKAGE,
        "subscriptionNotification": { "notificationType": 4, "purchaseToken": token, "subscriptionId": "paid.monthly" },
    }));
    assert_eq!(
        post_raw(
            &app,
            "/webhooks/play",
            &[("authorization", &bearer)],
            &purchased
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "paid");
    // Notifications for another app are not applied.
    let elsewhere = play_push(&json!({
        "packageName": "com.example.other",
        "voidedPurchaseNotification": { "purchaseToken": token, "productType": 1 },
    }));
    assert_eq!(
        post_raw(
            &app,
            "/webhooks/play",
            &[("authorization", &bearer)],
            &elsewhere
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "paid");
}

fn apple_transaction(user_id: Option<&str>, original: &str, expires_ms: i64) -> Value {
    let mut transaction = json!({
        "transactionId": format!("{original}1"),
        "originalTransactionId": original,
        "bundleId": BUNDLE,
        "productId": "paid.monthly",
        "type": "Auto-Renewable Subscription",
        "purchaseDate": unix_now() * 1000,
        "expiresDate": expires_ms,
        "environment": "Production",
        "signedDate": unix_now() * 1000,
    });
    if let Some(user_id) = user_id {
        transaction["appAccountToken"] = json!(payments::app_account_token(user_id));
    }
    transaction
}

fn apple_original_id() -> String {
    u64::from_str_radix(&random_id()[..12], 16)
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn app_store_transactions_and_notifications_must_chain_to_the_root() {
    let pki = ApplePki::new(true);
    let (base, _mock) = mock().await;
    let Some((app, _pool)) = app_with_pool(config(&base, Some(pki.root.clone()))).await else {
        return;
    };
    let buyer = user(&app).await;
    let other = user(&app).await;
    let (_, options) = call(
        &app,
        Method::GET,
        "/billing/purchase-options",
        Some(&buyer.token),
        None,
    )
    .await;
    assert_eq!(
        options["storekit"]["account_token"],
        json!(payments::app_account_token(&buyer.id))
    );

    let original = apple_original_id();
    let future_ms = FAR_FUTURE * 1000;
    let submit = |jws: String, user: &User| {
        let app = app.clone();
        let bearer = user.token.clone();
        async move {
            call(
                &app,
                Method::POST,
                "/billing/purchases",
                Some(&bearer),
                Some(json!({ "provider": "storekit", "token": jws })),
            )
            .await
            .0
        }
    };

    // Another account's transaction, an unbound one, a sandbox one, one signed
    // under a different root, one without Apple's markers, and a tampered one.
    let own = pki.sign(&apple_transaction(Some(&buyer.id), &original, future_ms));
    assert_eq!(submit(own.clone(), &other).await, StatusCode::FORBIDDEN);
    let unbound = pki.sign(&apple_transaction(None, &apple_original_id(), future_ms));
    assert_eq!(submit(unbound, &buyer).await, StatusCode::BAD_REQUEST);
    let mut sandbox = apple_transaction(Some(&buyer.id), &apple_original_id(), future_ms);
    sandbox["environment"] = json!("Sandbox");
    assert_eq!(
        submit(pki.sign(&sandbox), &buyer).await,
        StatusCode::BAD_REQUEST
    );
    let impostor = ApplePki::new(true);
    let forged = impostor.sign(&apple_transaction(Some(&buyer.id), &original, future_ms));
    assert_eq!(submit(forged, &buyer).await, StatusCode::BAD_REQUEST);
    let unmarked = ApplePki::new(false);
    assert!(
        appstore::verify_apple_jws(
            &unmarked.sign(&json!({})),
            std::slice::from_ref(&unmarked.root),
            unix_now()
        )
        .is_err()
    );
    let mut parts: Vec<&str> = own.split('.').collect();
    let tampered_payload = URL_SAFE_NO_PAD
        .encode(apple_transaction(Some(&buyer.id), &original, future_ms + 1).to_string());
    parts[1] = &tampered_payload;
    assert_eq!(
        submit(parts.join("."), &buyer).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(plan(&app, &buyer).await, "free");

    // The buyer's own signed transaction upgrades the account.
    assert_eq!(submit(own, &buyer).await, StatusCode::OK);
    assert_eq!(plan(&app, &buyer).await, "paid");

    // A REFUND notification carries the revoked transaction.
    let mut revoked = apple_transaction(Some(&buyer.id), &original, future_ms);
    revoked["revocationDate"] = json!(unix_now() * 1000);
    let notification = |transaction: &Value, pki: &ApplePki| {
        json!({
            "signedPayload": pki.sign(&json!({
                "notificationType": "REFUND",
                "notificationUUID": format!("{}-{}", random_id(), random_id()),
                "data": {
                    "bundleId": BUNDLE,
                    "environment": "Production",
                    "signedTransactionInfo": pki.sign(transaction),
                    "signedRenewalInfo": pki.sign(&json!({ "autoRenewStatus": 1, "originalTransactionId": original })),
                },
                "signedDate": unix_now() * 1000,
            }))
        })
        .to_string()
    };
    assert_eq!(
        post_raw(
            &app,
            "/webhooks/storekit",
            &[],
            &notification(&revoked, &impostor)
        )
        .await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(plan(&app, &buyer).await, "paid");
    assert_eq!(
        post_raw(
            &app,
            "/webhooks/storekit",
            &[],
            &notification(&revoked, &pki)
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "free");
}

#[tokio::test]
async fn app_store_renewal_info_decides_grace_and_cancellation() {
    let pki = ApplePki::new(true);
    let (base, _mock) = mock().await;
    let Some((app, _pool)) = app_with_pool(config(&base, Some(pki.root.clone()))).await else {
        return;
    };
    let buyer = user(&app).await;
    call(
        &app,
        Method::GET,
        "/billing/purchase-options",
        Some(&buyer.token),
        None,
    )
    .await;
    let original = apple_original_id();
    let send = |transaction: Value, renewal: Value, kind: &str| {
        let body = json!({
            "signedPayload": pki.sign(&json!({
                "notificationType": kind,
                "notificationUUID": format!("{}-{}", random_id(), random_id()),
                "data": {
                    "bundleId": BUNDLE,
                    "environment": "Production",
                    "signedTransactionInfo": pki.sign(&transaction),
                    "signedRenewalInfo": pki.sign(&renewal),
                },
            }))
        })
        .to_string();
        let app = app.clone();
        async move { post_raw(&app, "/webhooks/storekit", &[], &body).await }
    };
    // Subscribed by notification alone (the app never submitted).
    let expires = (unix_now() + 3600) * 1000;
    assert_eq!(
        send(
            apple_transaction(Some(&buyer.id), &original, expires),
            json!({ "autoRenewStatus": 1 }),
            "SUBSCRIBED"
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "paid");

    // Lapsed, but in the billing grace period: still paid.
    let expired = (unix_now() - 60) * 1000;
    let mut lapsed = apple_transaction(Some(&buyer.id), &original, expired);
    lapsed["purchaseDate"] = json!(unix_now() * 1000 + 1);
    assert_eq!(
        send(
            lapsed.clone(),
            json!({ "autoRenewStatus": 1, "isInBillingRetryPeriod": true, "gracePeriodExpiresDate": (unix_now() + 3600) * 1000 }),
            "DID_FAIL_TO_RENEW"
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "paid");

    // Grace over, still retrying: access suspended.
    assert_eq!(
        send(
            lapsed,
            json!({ "autoRenewStatus": 1, "isInBillingRetryPeriod": true }),
            "GRACE_PERIOD_EXPIRED"
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "free");

    // The notification of the first period, delivered late, does not bring the
    // plan back although that transaction claimed to run on.
    let mut late = apple_transaction(Some(&buyer.id), &original, expires);
    late["purchaseDate"] = json!((unix_now() - 3600) * 1000);
    assert_eq!(
        send(late, json!({ "autoRenewStatus": 1 }), "DID_RENEW").await,
        StatusCode::OK
    );
    assert_eq!(plan(&app, &buyer).await, "free");
}

#[tokio::test]
async fn deleting_an_account_cancels_its_card_subscription() {
    let (base, mock) = mock().await;
    let Some((app, pool)) = app_with_pool(config(&base, None)).await else {
        return;
    };
    let buyer = user(&app).await;
    let customer = format!("cus_{}", random_id());
    let subscription = format!("sub_{}", random_id());
    mock.lock().unwrap().stripe_subscriptions.insert(
        subscription.clone(),
        stripe_subscription_object(&subscription, &customer, &buyer.id, "active"),
    );
    let created = json!({
        "id": format!("evt_{}", random_id()),
        "type": "customer.subscription.created",
        "data": { "object": { "id": subscription } },
    });
    assert_eq!(stripe_event(&app, &created).await, StatusCode::OK);
    assert_eq!(plan(&app, &buyer).await, "paid");

    let (status, body) = call(
        &app,
        Method::POST,
        "/v1/auth/challenge",
        None,
        Some(json!({ "device_id": hex(&buyer.keys.public().device_id()) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let nonce = unhex(body["nonce"].as_str().unwrap()).unwrap();
    let user_bytes: [u8; 32] = unhex(&buyer.id).unwrap().try_into().unwrap();
    let nonce_bytes: [u8; 32] = nonce.clone().try_into().unwrap();
    let signature = buyer.keys.sign(
        SignContext::AccountDeletion,
        &account_deletion_message(&user_bytes, &nonce_bytes),
    );
    let (status, body) = call(
        &app,
        Method::POST,
        &format!("/v1/accounts/{}/delete", buyer.id),
        Some(&buyer.token),
        Some(json!({ "nonce": hex(&nonce), "signature": hex(&signature) })),
    )
    .await;
    assert!(status.is_success(), "{status} {body}");
    assert!(mock.lock().unwrap().stripe_canceled.contains(&subscription));
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM billing_customers WHERE user_id = $1)
              + (SELECT count(*) FROM billing_subscriptions WHERE user_id = $1)",
    )
    .bind(&buyer.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}
