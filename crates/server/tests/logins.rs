//! Usernames and passwords (ADR 0013) against a real PostgreSQL. See `accounts_auth.rs`.

use axum::Router;
use axum::http::{Method, StatusCode};
use crypto::chain::{append, device_record, genesis, possession_proof, verify_chain};
use crypto::keys::DeviceKeys;
use proto::ChainOp;
use serde_json::{Value, json};
use sharely_server::accounts::hex;

mod common;
use common::*;

fn username(tag: &str) -> String {
    format!("{tag}-{}", &hex(&crypto::random_key())[..12])
}

/// Its email address is made from the username.
fn login_json(username: &str, byte: u8) -> Value {
    let lock = |byte: u8| json!({ "proof": hex(&[byte; 32]), "sealed": hex(&[byte; 72]) });
    json!({
        "username": username,
        "contact": format!("{}@example.com", username.to_lowercase()),
        "salt": hex(&[byte; 16]),
        "vault_id": hex(&[byte; 16]),
        "password": lock(byte),
        "recovery": lock(byte + 1),
        "sealed_key": hex(&[byte; 136]),
    })
}

async fn open(app: &Router, username: &str, proof: u8, recovery: bool) -> (StatusCode, Value) {
    let body = json!({ "name": username, "proof": hex(&[proof; 32]), "recovery": recovery });
    call(app, Method::POST, "/v1/auth/login", None, Some(body)).await
}

#[tokio::test]
async fn an_account_starts_with_a_login_that_only_its_secrets_open() {
    let Some(app) = app().await else { return };
    let name = username("ann");
    let create = |keys: &DeviceKeys, login: Value| {
        let mut body = chain_json(&[genesis(keys, "web", 1).unwrap()]);
        body["login"] = login;
        let app = app.clone();
        async move { call(&app, Method::POST, "/v1/accounts", None, Some(body)).await }
    };
    let keys = DeviceKeys::generate();
    assert_eq!(
        create(&keys, login_json(&name, 1)).await.0,
        StatusCode::CREATED
    );

    let (status, opened) = open(&app, &name, 1, false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(opened["lock"], hex(&[1; 72]));
    assert_eq!(opened["sealed_key"], hex(&[1; 136]));
    let (status, opened) = open(&app, &name, 2, true).await;
    assert_eq!(
        (status, &opened["lock"]),
        (StatusCode::OK, &json!(hex(&[2; 72])))
    );

    // Neither secret works as the other, and an unknown name answers like a wrong password.
    assert_eq!(open(&app, &name, 1, true).await.0, StatusCode::UNAUTHORIZED);
    let wrong = open(&app, &name, 2, false).await;
    assert_eq!(wrong.0, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong, open(&app, &username("nobody"), 2, false).await);

    // The email address works like the username, and both share one salt.
    let email = format!("{name}@example.com");
    assert_eq!(open(&app, &email, 1, false).await.0, StatusCode::OK);
    let salt = |name: String| {
        let app = app.clone();
        async move {
            let body = Some(json!({ "name": name }));
            let (status, body) = call(&app, Method::POST, "/v1/auth/salt", None, body).await;
            assert_eq!(status, StatusCode::OK);
            body["salt"].as_str().unwrap().to_owned()
        }
    };
    assert_eq!(salt(name.clone()).await, hex(&[1; 16]));
    assert_eq!(salt(email.clone()).await, hex(&[1; 16]));
    // An unknown name gets a salt too, and the same one each time.
    let unknown = salt("nobody-here".to_owned()).await;
    assert_eq!(unknown.len(), 32);
    assert_eq!(unknown, salt("nobody-here".to_owned()).await);
    assert_ne!(unknown, salt("nobody-there".to_owned()).await);

    // A taken name leaves no account behind.
    let other = DeviceKeys::generate();
    let (status, body) = create(&other, login_json(&name, 5)).await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::CONFLICT, &json!("that username is taken"))
    );
    assert_eq!(login(&app, &other).await.0, StatusCode::UNAUTHORIZED);
    for bad in [
        "ab",
        "Ann",
        "-ann",
        "12345678",
        "ann@example.com",
        &"a".repeat(31),
    ] {
        assert_eq!(
            create(&other, login_json(bad, 5)).await.0,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    let mut same_email = login_json(&username("dan"), 5);
    same_email["contact"] = json!(email);
    let (status, body) = create(&other, same_email).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body["error"],
        "that email address or phone number already has an account"
    );
    for bad in [
        "",
        "ann",
        "ann@",
        "@example.com",
        "ann@example",
        "a b@example.com",
        "9876543210",
        "+91 98765",
        "+0123456789",
    ] {
        let mut login = login_json(&username("dan"), 5);
        login["contact"] = json!(bad);
        assert_eq!(
            create(&other, login).await.0,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    let mut malformed = login_json(&username("cat"), 5);
    malformed["sealed_key"] = json!(hex(&[0; 300]));
    assert_eq!(create(&other, malformed).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_login_is_changed_only_by_the_accounts_devices_and_its_own_vault() {
    let Some(app) = app().await else { return };
    let (web, phone) = (DeviceKeys::generate(), DeviceKeys::generate());
    let chain = new_account(&app, &web).await;
    let user = verify_chain(&chain).unwrap().user_id;
    let token = login(&app, &web).await.1.unwrap();
    let send = |method: Method, path: &'static str, token: Option<String>, body: Option<Value>| {
        let app = app.clone();
        async move { call(&app, method, path, token.as_deref(), body).await }
    };
    assert_eq!(
        send(Method::GET, "/v1/login", Some(token.clone()), None).await,
        (StatusCode::OK, Value::Null)
    );
    assert_eq!(
        send(Method::GET, "/v1/login", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );

    let name = username("bob");
    let set = send(
        Method::PUT,
        "/v1/login",
        Some(token.clone()),
        Some(login_json(&name, 1)),
    )
    .await;
    assert_eq!(set.0, StatusCode::NO_CONTENT);
    let (_, stored) = send(Method::GET, "/v1/login", Some(token.clone()), None).await;
    assert_eq!(stored["username"], name);
    assert_eq!(stored["key_device"], hex(&web.public().device_id()));

    // Changing the password keeps the recovery code; another vault's boxes are refused.
    let lock = json!({ "proof": hex(&[9; 32]), "sealed": hex(&[9; 72]) });
    let stale = json!({ "vault_id": hex(&[7; 16]), "password": lock });
    assert_eq!(
        send(Method::PATCH, "/v1/login", Some(token.clone()), Some(stale))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let change = json!({ "vault_id": hex(&[1; 16]), "password": lock });
    assert_eq!(
        send(
            Method::PATCH,
            "/v1/login",
            Some(token.clone()),
            Some(change)
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        open(&app, &name, 1, false).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(open(&app, &name, 9, false).await.0, StatusCode::OK);
    assert_eq!(open(&app, &name, 2, true).await.0, StatusCode::OK);

    // Moving to a phone number frees the email address.
    let digits: String = crypto::random_key()[..10]
        .iter()
        .map(|b| char::from(b'0' + b % 10))
        .collect();
    let phone_number = format!("+91{digits}");
    let change = json!({ "vault_id": hex(&[1; 16]), "contact": phone_number });
    assert_eq!(
        send(
            Method::PATCH,
            "/v1/login",
            Some(token.clone()),
            Some(change)
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(open(&app, &phone_number, 9, false).await.0, StatusCode::OK);
    assert_eq!(
        open(&app, &format!("{name}@example.com"), 9, false).await.0,
        StatusCode::UNAUTHORIZED
    );

    // The signed-out key device is taken over once.
    let parked = |path| send(Method::POST, path, Some(token.clone()), None);
    assert_eq!(parked("/v1/login/claim").await.1["claimed"], false);
    assert_eq!(parked("/v1/login/park").await.1["claimed"], true);
    assert_eq!(parked("/v1/login/claim").await.1["claimed"], true);
    assert_eq!(parked("/v1/login/claim").await.1["claimed"], false);

    // Another device takes over the key, so the first can be removed.
    let mut chain = chain;
    let device = device_record(&phone, "phone");
    let possession = possession_proof(&phone, &user, &device).unwrap();
    chain.push(append(&chain, &web, ChainOp::Add { device, possession }, 2).unwrap());
    let path = format!("/v1/accounts/{}/chain", hex(&user));
    let put_chain = |chain: Value| call(&app, Method::PUT, &path, None, Some(chain));
    assert_eq!(put_chain(chain_json(&chain)).await.0, StatusCode::OK);
    let phone_token = login(&app, &phone).await.1.unwrap();
    // Only the key's own device can be parked.
    assert_eq!(
        send(
            Method::POST,
            "/v1/login/park",
            Some(phone_token.clone()),
            None
        )
        .await
        .1["claimed"],
        false
    );
    let revoke = ChainOp::Revoke {
        device_id: web.public().device_id(),
    };
    chain.push(append(&chain, &phone, revoke, 3).unwrap());
    assert_eq!(put_chain(chain_json(&chain)).await.0, StatusCode::OK);
    assert_eq!(
        open(&app, &name, 9, false).await.0,
        StatusCode::CONFLICT,
        "its key device is gone"
    );
    let reseal = json!({ "vault_id": hex(&[1; 16]), "sealed_key": hex(&[3; 136]) });
    assert_eq!(
        send(Method::PATCH, "/v1/login", Some(phone_token), Some(reseal))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (status, opened) = open(&app, &name, 9, false).await;
    assert_eq!(
        (status, &opened["sealed_key"]),
        (StatusCode::OK, &json!(hex(&[3; 136])))
    );
}

#[tokio::test]
async fn guessing_at_one_username_is_limited() {
    let Some(app) = app().await else { return };
    let name = username("eve");
    for _ in 0..20 {
        assert_eq!(
            open(&app, &name, 1, false).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        open(&app, &name, 1, false).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        open(&app, &username("eve"), 1, false).await.0,
        StatusCode::UNAUTHORIZED
    );
}
