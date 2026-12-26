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
        "sealed_key": hex(&[byte; 136]),
    })
}

async fn open(app: &Router, username: &str, proof: u8) -> (StatusCode, Value) {
    let body = json!({ "name": username, "proof": hex(&[proof; 32]) });
    call(app, Method::POST, "/v1/auth/login", None, Some(body)).await
}

#[tokio::test]
async fn an_account_starts_with_a_login_that_only_its_password_opens() {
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

    let (status, opened) = open(&app, &name, 1).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(opened["lock"], hex(&[1; 72]));
    assert_eq!(opened["sealed_key"], hex(&[1; 136]));

    // An unknown name answers like a wrong password.
    let wrong = open(&app, &name, 2).await;
    assert_eq!(wrong.0, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong, open(&app, &username("nobody"), 2).await);

    // The email address works like the username, and both share one salt.
    let email = format!("{name}@example.com");
    assert_eq!(open(&app, &email, 1).await.0, StatusCode::OK);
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

    // Another vault's boxes are refused.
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
    assert_eq!(open(&app, &name, 1).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(open(&app, &name, 9).await.0, StatusCode::OK);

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
    assert_eq!(open(&app, &phone_number, 9).await.0, StatusCode::OK);
    assert_eq!(
        open(&app, &format!("{name}@example.com"), 9).await.0,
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
        open(&app, &name, 9).await.0,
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
    let (status, opened) = open(&app, &name, 9).await;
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
        assert_eq!(open(&app, &name, 1).await.0, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(open(&app, &name, 1).await.0, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        open(&app, &username("eve"), 1).await.0,
        StatusCode::UNAUTHORIZED
    );
}

/// An SMTP server that keeps the subjects it is sent, each with its recipient.
async fn mailbox() -> (u16, std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mails = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = mails.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let kept = kept.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"220 test\r\n").await.unwrap();
                let (mut to, mut subject, mut data) = (String::new(), String::new(), false);
                while let Ok(Some(line)) = lines.next_line().await {
                    let answer = if data {
                        if let Some(text) = line.strip_prefix("Subject: ") {
                            subject = text.to_owned();
                        }
                        if line != "." {
                            continue;
                        }
                        data = false;
                        kept.lock().unwrap().push((to.clone(), subject.clone()));
                        "250 kept"
                    } else if line == "DATA" {
                        data = true;
                        "354 go on"
                    } else {
                        if let Some(address) = line.strip_prefix("RCPT TO:<") {
                            to = address.trim_end_matches('>').to_owned();
                        }
                        "250 ok"
                    };
                    write
                        .write_all(format!("{answer}\r\n").as_bytes())
                        .await
                        .unwrap();
                }
            });
        }
    });
    (port, mails)
}

#[tokio::test]
async fn an_emailed_code_confirms_an_address_and_sets_a_forgotten_password() {
    let Some(pool) = pool().await else { return };
    let (port, mails) = mailbox().await;
    let mail = sharely_server::mail::Mail::new(
        &format!("smtp://127.0.0.1:{port}"),
        "Sharely <codes@example.com>",
        [5; 32],
    )
    .unwrap();
    let app = sharely_server::router(sharely_server::AppState::new(pool).with_mail(mail));
    let post = |path: &'static str, body: Value| {
        let app = app.clone();
        async move { call(&app, Method::POST, path, None, Some(body)).await }
    };
    // The newest code sent to an address, once there are `count`.
    let code = |to: String, count: usize| {
        let mails = mails.clone();
        async move {
            for _ in 0..200 {
                let mine: Vec<String> = mails
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(recipient, _)| *recipient == to)
                    .map(|(_, subject)| subject[..6].to_owned())
                    .collect();
                assert!(mine.len() <= count);
                if mine.len() == count {
                    return mine[count - 1].clone();
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            panic!("no code came");
        }
    };
    let other_than = |code: &str| if code == "000000" { "111111" } else { "000000" };

    let name = username("fay");
    let email = format!("{name}@example.com");
    let new = |code: Option<&str>| {
        let mut login = login_json(&name, 1);
        login["vault_key"] = json!(hex(&[8; 32]));
        login["code"] = json!(code);
        login
    };
    let keys = DeviceKeys::generate();
    let create = |login: Value| {
        let mut body = chain_json(&[genesis(&keys, "web", 1).unwrap()]);
        body["login"] = login;
        post("/v1/accounts", body)
    };
    assert_eq!(create(new(None)).await.0, StatusCode::FORBIDDEN);
    let ask = json!({ "contact": email, "username": name });
    assert_eq!(
        post("/v1/auth/confirm", ask.clone()).await.0,
        StatusCode::NO_CONTENT
    );
    let sent = code(email.clone(), 1).await;
    assert_eq!(
        create(new(Some(other_than(&sent)))).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(create(new(Some(&sent))).await.0, StatusCode::CREATED);

    // Neither the address nor the name can be asked for again.
    assert_eq!(post("/v1/auth/confirm", ask).await.0, StatusCode::CONFLICT);
    let same_name = json!({ "contact": format!("x{email}"), "username": name });
    let (status, body) = post("/v1/auth/confirm", same_name).await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::CONFLICT, &json!("that username is taken"))
    );
    let phone = json!({ "contact": "+919876543210" });
    assert_eq!(
        post("/v1/auth/confirm", phone).await.0,
        StatusCode::BAD_REQUEST
    );

    // An unknown name answers alike, and gets nothing.
    let reset = |code: String| post("/v1/auth/reset", json!({ "name": email, "code": code }));
    let forgot = |name: String| post("/v1/auth/forgot", json!({ "name": name }));
    assert_eq!(
        forgot(username("nobody")).await,
        (StatusCode::NO_CONTENT, Value::Null)
    );
    assert_eq!(
        reset(sent).await.0,
        StatusCode::FORBIDDEN,
        "a code for something else"
    );
    assert_eq!(
        forgot(name.clone()).await,
        (StatusCode::NO_CONTENT, Value::Null)
    );
    let sent = code(email.clone(), 2).await;
    let (status, opened) = reset(sent.clone()).await;
    assert_eq!(status, StatusCode::OK, "{opened}");
    assert_eq!(opened["vault_key"], hex(&[8; 32]));
    assert_eq!(opened["sealed_key"], hex(&[1; 136]));
    assert_eq!(
        reset(sent).await.0,
        StatusCode::FORBIDDEN,
        "a code works once"
    );

    // Five wrong codes, and the right one is no longer taken.
    forgot(email.clone()).await;
    let sent = code(email.clone(), 3).await;
    for _ in 0..5 {
        assert_eq!(
            reset(other_than(&sent).to_owned()).await.0,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(reset(sent).await.0, StatusCode::FORBIDDEN);

    // Moving to another address needs a code sent there; one confirmed before does not.
    let token = login(&app, &keys).await.1.unwrap();
    let send = |method: Method, path: &'static str, body: Option<Value>| {
        let (app, token) = (app.clone(), token.clone());
        async move { call(&app, method, path, Some(&token), body).await }
    };
    let moved = format!("new-{email}");
    let change = |contact: &str, code: Option<&str>| json!({ "vault_id": hex(&[1; 16]), "contact": contact, "code": code, "vault_key": hex(&[8; 32]) });
    let patch = |body: Value| send(Method::PATCH, "/v1/login", Some(body));
    assert_eq!(patch(change(&email, None)).await.0, StatusCode::NO_CONTENT);
    assert_eq!(patch(change(&moved, None)).await.0, StatusCode::FORBIDDEN);
    let ask = json!({ "contact": moved });
    assert_eq!(
        send(Method::POST, "/v1/login/confirm", Some(ask)).await.0,
        StatusCode::NO_CONTENT
    );
    let sent = code(moved.clone(), 1).await;
    assert_eq!(
        patch(change(&moved, Some(&sent))).await.0,
        StatusCode::NO_CONTENT
    );
    let record = || send(Method::GET, "/v1/login", None);
    let stored = record().await.1;
    assert_eq!(
        (&stored["contact"], &stored["recoverable"]),
        (&json!(moved), &json!(true))
    );

    // Nothing can be sent to a phone number, so there is nothing to give back.
    let digits: String = crypto::random_key()[..10]
        .iter()
        .map(|b| char::from(b'0' + b % 10))
        .collect();
    assert_eq!(
        patch(change(&format!("+91{digits}"), None)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(record().await.1["recoverable"], false);

    // One address gets five codes at once, then has to wait.
    let mut last = StatusCode::NO_CONTENT;
    let patient = json!({ "contact": format!("{}@example.com", username("gus")) });
    for _ in 0..6 {
        last = post("/v1/auth/confirm", patient.clone()).await.0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}
