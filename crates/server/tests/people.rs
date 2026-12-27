//! People and groups (ADR 0015) against a real PostgreSQL. Needs TEST_DATABASE_URL.

use axum::Router;
use axum::http::{Method, StatusCode};
use crypto::chain::genesis;
use crypto::keys::DeviceKeys;
use serde_json::{Value, json};
use sharely_server::accounts::hex;

mod common;
use common::*;

struct Someone {
    name: String,
    user: String,
    device: String,
    token: String,
}

async fn someone(app: &Router, tag: &str) -> Someone {
    let name = format!("{tag}-{}", &hex(&crypto::random_key())[..12]);
    let keys = DeviceKeys::generate();
    let mut body = chain_json(&[genesis(&keys, "web", 1).unwrap()]);
    body["login"] = json!({
        "username": name, "contact": format!("{name}@example.com"), "salt": hex(&[1; 16]),
        "vault_id": hex(&[1; 16]), "sealed_key": hex(&[1; 136]),
        "password": { "proof": hex(&[1; 32]), "sealed": hex(&[1; 72]) },
    });
    let (status, made) = call(app, Method::POST, "/v1/accounts", None, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let token = login(app, &keys).await.1.unwrap();
    Someone {
        name,
        user: made["user_id"].as_str().unwrap().to_owned(),
        device: hex(&keys.public().device_id()),
        token,
    }
}

async fn post(app: &Router, who: &Someone, path: &str, body: Value) -> (StatusCode, Value) {
    call(app, Method::POST, path, Some(&who.token), Some(body)).await
}

async fn delete(app: &Router, who: &Someone, path: String) -> StatusCode {
    call(app, Method::DELETE, &path, Some(&who.token), None)
        .await
        .0
}

async fn list(app: &Router, who: &Someone) -> Value {
    let (status, value) = call(app, Method::GET, "/v1/people", Some(&who.token), None).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    value
}

async fn states(app: &Router, who: &Someone) -> Vec<(String, String)> {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    list(app, who).await["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| (text(&one["username"]), text(&one["state"])))
        .collect()
}

async fn connect(app: &Router, a: &Someone, b: &Someone) {
    let asked = post(app, a, "/v1/people", json!({ "name": b.name })).await;
    assert_eq!(asked.0, StatusCode::OK);
    let path = format!("/v1/people/{}/accept", a.user);
    assert_eq!(
        post(app, b, &path, json!({})).await.0,
        StatusCode::NO_CONTENT
    );
}

fn one(who: &Someone, state: &str) -> Vec<(String, String)> {
    vec![(who.name.clone(), state.to_owned())]
}

#[tokio::test]
async fn people_connect_only_once_the_other_accepts() {
    let Some(app) = app().await else { return };
    let (ann, ben) = (someone(&app, "ann").await, someone(&app, "ben").await);
    // By email address, in any case; the answer names only the username.
    let email = format!("{}@EXAMPLE.com", ben.name);
    let (status, asked) = post(&app, &ann, "/v1/people", json!({ "name": email })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(asked["username"], json!(ben.name));
    assert_eq!(asked["state"], "asked");
    assert_eq!(states(&app, &ann).await, one(&ben, "asked"));
    assert_eq!(states(&app, &ben).await, one(&ann, "asks"));
    // Only the one who was asked can accept.
    let own = format!("/v1/people/{}/accept", ben.user);
    assert_eq!(
        post(&app, &ann, &own, json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    let path = format!("/v1/people/{}/accept", ann.user);
    assert_eq!(
        post(&app, &ben, &path, json!({})).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(states(&app, &ann).await, one(&ben, "friend"));
    assert_eq!(states(&app, &ben).await, one(&ann, "friend"));
    // Either of them can end it.
    delete(&app, &ann, format!("/v1/people/{}", ben.user)).await;
    assert_eq!(states(&app, &ben).await, []);

    for (name, status) in [
        (ann.name.as_str(), StatusCode::BAD_REQUEST),
        ("nobody-at-all-here", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            post(&app, &ann, "/v1/people", json!({ "name": name }))
                .await
                .0,
            status
        );
    }
}

#[tokio::test]
async fn a_declined_request_stays_away_until_the_other_side_asks() {
    let Some(app) = app().await else { return };
    let (ann, ben) = (someone(&app, "ann").await, someone(&app, "ben").await);
    let ask = json!({ "name": ben.name });
    post(&app, &ann, "/v1/people", ask.clone()).await;
    delete(&app, &ben, format!("/v1/people/{}", ann.user)).await;
    assert_eq!(states(&app, &ben).await, []);
    // The asker is not told, and cannot bring it back.
    assert_eq!(states(&app, &ann).await, one(&ben, "asked"));
    delete(&app, &ann, format!("/v1/people/{}", ben.user)).await;
    assert_eq!(
        post(&app, &ann, "/v1/people", ask).await.1["state"],
        "asked"
    );
    assert_eq!(states(&app, &ben).await, []);
    let asked = post(&app, &ben, "/v1/people", json!({ "name": ann.name })).await;
    assert_eq!(asked.1["state"], "friend");
    assert_eq!(states(&app, &ann).await, one(&ben, "friend"));
}

#[tokio::test]
async fn an_account_needs_a_username_to_ask() {
    let Some(app) = app().await else { return };
    let ben = someone(&app, "ben").await;
    let keys = DeviceKeys::generate();
    new_account(&app, &keys).await;
    let token = login(&app, &keys).await.1.unwrap();
    let body = json!({ "name": ben.name });
    let asked = call(&app, Method::POST, "/v1/people", Some(&token), Some(body)).await;
    assert_eq!(asked.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_group_holds_who_accepted_and_its_owner_decides() {
    let Some(app) = app().await else { return };
    let owner = someone(&app, "owner").await;
    let (ben, eve) = (someone(&app, "ben").await, someone(&app, "eve").await);
    connect(&app, &owner, &ben).await;
    let new = |members: Value| json!({ "name": "Family", "members": members });
    // Strangers cannot be pulled into a group.
    let refused = post(&app, &owner, "/v1/groups", new(json!([ben.user, eve.user]))).await;
    assert_eq!(refused.0, StatusCode::FORBIDDEN);
    assert_eq!(list(&app, &owner).await["groups"], json!([]));
    let (status, made) = post(&app, &owner, "/v1/groups", new(json!([ben.user]))).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let path = format!("/v1/groups/{}", made["group_id"].as_str().unwrap());

    let seen = list(&app, &ben).await["groups"][0].clone();
    assert_eq!(seen["name"], "Family");
    assert_eq!(seen["accepted"], false);
    let join = format!("{path}/accept");
    assert_eq!(
        post(&app, &eve, &join, json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post(&app, &ben, &join, json!({})).await.0,
        StatusCode::NO_CONTENT
    );
    let members = list(&app, &owner).await["groups"][0]["members"].clone();
    assert!(
        members
            .as_array()
            .unwrap()
            .iter()
            .all(|one| one["accepted"] == true)
    );

    // A member can neither invite, remove others, nor end it.
    connect(&app, &ben, &eve).await;
    let more = json!({ "members": [eve.user] });
    let invite = format!("{path}/members");
    assert_eq!(
        post(&app, &ben, &invite, more.clone()).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        delete(&app, &ben, format!("{invite}/{}", owner.user)).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        delete(&app, &ben, path.clone()).await,
        StatusCode::NOT_FOUND
    );
    connect(&app, &owner, &eve).await;
    assert_eq!(
        post(&app, &owner, &invite, more).await.0,
        StatusCode::NO_CONTENT
    );

    // The owner takes someone out, another leaves, and the group ends.
    assert_eq!(
        delete(&app, &owner, format!("{invite}/{}", ben.user)).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(list(&app, &ben).await["groups"], json!([]));
    assert_eq!(
        delete(&app, &eve, format!("{invite}/{}", eve.user)).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(delete(&app, &owner, path).await, StatusCode::NO_CONTENT);
    assert_eq!(list(&app, &owner).await["groups"], json!([]));
}

#[tokio::test]
async fn a_public_group_is_found_and_joined_and_its_admin_may_write_alone() {
    let Some(app) = app().await else { return };
    let (admin, ben, eve) = (
        someone(&app, "admin").await,
        someone(&app, "ben").await,
        someone(&app, "eve").await,
    );
    let name = format!("Club {}", &admin.name[6..]);
    let new = json!({ "name": name, "members": [], "public": true, "admin_only": true });
    let (_, made) = post(&app, &admin, "/v1/groups", new).await;
    let id = made["group_id"].as_str().unwrap();
    let path = format!("/v1/groups/{id}");
    let find = async |who: &Someone| {
        let search = format!(
            "/v1/groups/public?name={}",
            name[5..].to_uppercase().replace(' ', "%20")
        );
        let (_, found) = call(&app, Method::GET, &search, Some(&who.token), None).await;
        found["groups"].clone()
    };
    let expected = json!([{ "group_id": id, "name": name, "admin": admin.name, "members": 1, "admin_only": true }]);
    // Only the admin's friends find it, or can join when they know its id.
    let path_in = format!("{path}/accept");
    assert_eq!(find(&ben).await, json!([]));
    assert_eq!(
        post(&app, &ben, &path_in, json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    connect(&app, &admin, &ben).await;
    connect(&app, &eve, &admin).await;
    assert_eq!(find(&ben).await, expected);
    assert_eq!(find(&admin).await, json!([]), "already in it");

    let join = format!("{path}/accept");
    for who in [&ben, &eve] {
        let joined = post(&app, who, &join, json!({})).await.0;
        assert_eq!(joined, StatusCode::NO_CONTENT);
    }
    assert_eq!(find(&ben).await, json!([]));
    let group = list(&app, &ben).await["groups"][0].clone();
    assert_eq!(group["accepted"], true);
    assert_eq!(group["public"], true);
    assert_eq!(group["members"].as_array().unwrap().len(), 3);

    // Only the admin writes, until they change that; nobody else can.
    let write = async |who: &Someone| {
        let message = json!({ "group": id, "message_id": hex(&crypto::random_key()[..16]), "header": "01", "body": "02" });
        post(&app, who, "/v1/chat/messages", message).await.0
    };
    assert_eq!(write(&admin).await, StatusCode::CREATED);
    assert_eq!(write(&ben).await, StatusCode::FORBIDDEN);
    let change = async |who: &Someone, public: bool, admin_only: bool| {
        let body = Some(json!({ "public": public, "admin_only": admin_only }));
        call(&app, Method::PUT, &path, Some(&who.token), body)
            .await
            .0
    };
    assert_eq!(change(&ben, true, false).await, StatusCode::NOT_FOUND);
    assert_eq!(change(&admin, true, false).await, StatusCode::NO_CONTENT);
    assert_eq!(write(&ben).await, StatusCode::CREATED);

    // Who was taken out stays out; who left can come back, while it is public.
    let member = |who: &Someone| format!("{path}/members/{}", who.user);
    delete(&app, &admin, member(&ben)).await;
    assert_eq!(find(&ben).await, json!([]));
    let again = post(&app, &ben, &join, json!({})).await.0;
    assert_eq!(again, StatusCode::FORBIDDEN);
    let invite = json!({ "members": [ben.user] });
    post(&app, &admin, &format!("{path}/members"), invite).await;
    // Invited, it is there to join as well.
    assert_eq!(find(&ben).await[0]["group_id"], id);
    let again = post(&app, &ben, &join, json!({})).await.0;
    assert_eq!(again, StatusCode::NO_CONTENT);
    delete(&app, &eve, member(&eve)).await;
    assert_eq!(find(&eve).await[0]["members"], 2);
    change(&admin, false, false).await;
    assert_eq!(find(&eve).await, json!([]));
    let again = post(&app, &eve, &join, json!({})).await.0;
    assert_eq!(again, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn contacts_with_an_account_are_found_unless_they_hide() {
    let Some(app) = app().await else { return };
    let (ann, ben, eve) = (
        someone(&app, "ann").await,
        someone(&app, "ben").await,
        someone(&app, "eve").await,
    );
    let address = |who: &Someone| format!("{}@example.com", who.name);
    let find = async |contacts: Vec<String>| {
        let body = json!({ "contacts": contacts });
        post(&app, &ann, "/v1/people/find", body).await
    };
    let all = vec![
        address(&ann),
        format!(" {} ", address(&ben).to_uppercase()),
        address(&eve),
        "nobody@example.com".to_owned(),
        "+4915112345678".to_owned(),
    ];
    let names = |found: &Value| -> Vec<String> {
        let list = found["people"].as_array().unwrap().iter();
        list.map(|one| one["username"].as_str().unwrap().to_owned())
            .collect()
    };
    connect(&app, &ann, &ben).await;
    let (_, found) = find(all.clone()).await;
    assert_eq!(names(&found), [ben.name.clone(), eve.name.clone()]);
    assert_eq!(found["people"][0]["contact"], address(&ben));
    assert_eq!(found["people"][0]["state"], "friend");
    assert_eq!(found["people"][1]["state"], Value::Null);

    // Who hides is not found by address, only by username.
    assert_eq!(list(&app, &eve).await["findable"], true);
    let hide = Some(json!({ "findable": false }));
    let path = "/v1/people/findable";
    let hidden = call(&app, Method::PUT, path, Some(&eve.token), hide)
        .await
        .0;
    assert_eq!(hidden, StatusCode::NO_CONTENT);
    assert_eq!(list(&app, &eve).await["findable"], false);
    assert_eq!(names(&find(all).await.1), std::slice::from_ref(&ben.name));
    let ask = async |name: String| {
        post(&app, &ann, "/v1/people", json!({ "name": name }))
            .await
            .0
    };
    assert_eq!(ask(address(&eve)).await, StatusCode::NOT_FOUND);
    assert_eq!(ask(eve.name.clone()).await, StatusCode::OK);

    // Not a way to try out long lists.
    let many = |from: usize, to: usize| (from..to).map(|n| format!("{n}@example.com")).collect();
    assert_eq!(find(many(0, 1001)).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(find(many(0, 900)).await.0, StatusCode::OK);
    assert_eq!(find(many(0, 900)).await.0, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn who_is_blocked_reaches_nobody_until_unblocked() {
    let Some(app) = app().await else { return };
    let (ann, ben, eve) = (
        someone(&app, "ann").await,
        someone(&app, "ben").await,
        someone(&app, "eve").await,
    );
    connect(&app, &ann, &ben).await;
    let write = async |from: &Someone, to: &Someone| {
        let message = json!({ "friend": to.user, "message_id": hex(&crypto::random_key()[..16]), "header": "01", "body": "02" });
        post(&app, from, "/v1/chat/messages", message).await.0
    };
    let set = async |method: Method, whom: &Someone| {
        let path = format!("/v1/people/{}/block", whom.user);
        call(&app, method, &path, Some(&ann.token), None).await.0
    };
    let room = "BL2CKS";
    let (a, b) = (
        nearby(&app, Some(&ann.token), "Ann", room).await,
        nearby(&app, Some(&ben.token), "Ben", room).await,
    );
    assert_eq!(sees(&app, &a).await.as_array().unwrap().len(), 1);
    assert_eq!(write(&ben, &ann).await, StatusCode::CREATED);

    assert_eq!(set(Method::PUT, &ben).await, StatusCode::NO_CONTENT);
    assert_eq!(list(&app, &ann).await["blocked"][0]["user_id"], ben.user);
    // They are not told by whom.
    assert_eq!(list(&app, &ben).await["blocked"], json!([]));
    for (from, to) in [(&ann, &ben), (&ben, &ann)] {
        assert_eq!(write(from, to).await, StatusCode::FORBIDDEN);
    }
    for token in [&a, &b] {
        let body = Some(json!({ "version": "x" }));
        let (_, news) = call(&app, Method::POST, "/v1/nearby/news", Some(token), body).await;
        assert_eq!(news["peers"], json!([]));
    }
    let contacts = json!({ "contacts": [format!("{}@example.com", ann.name)] });
    let (_, found) = post(&app, &ben, "/v1/people/find", contacts).await;
    assert_eq!(found["people"], json!([]));

    // A request from someone blocked stays out of sight, and looks as any other to them.
    assert_eq!(set(Method::PUT, &eve).await, StatusCode::NO_CONTENT);
    let (_, asked) = post(&app, &eve, "/v1/people", json!({ "name": ann.name })).await;
    assert_eq!(asked["state"], "asked");
    let people = list(&app, &ann).await["people"].clone();
    assert_eq!(people.as_array().unwrap().len(), 1);
    let own = post(&app, &ann, "/v1/people", json!({ "name": eve.name })).await;
    assert_eq!(own.0, StatusCode::CONFLICT);

    assert_eq!(set(Method::DELETE, &ben).await, StatusCode::NO_CONTENT);
    assert_eq!(write(&ben, &ann).await, StatusCode::CREATED);
    assert_eq!(sees(&app, &a).await.as_array().unwrap().len(), 1);
}

/// Stands in for Google: one code, two pages of contacts. Returns its address and whether
/// access was given back.
async fn google() -> (String, std::sync::Arc<std::sync::atomic::AtomicBool>) {
    use axum::{extract::Query, http::HeaderMap, routing};
    use std::sync::atomic::{AtomicBool, Ordering};
    let returned = std::sync::Arc::new(AtomicBool::new(false));
    let given_back = returned.clone();
    let token = async |body: String| {
        for part in [
            "grant_type=authorization_code",
            "client_id=the-id",
            "client_secret=the-secret",
            "code_verifier=the-verifier",
            "redirect_uri=http%3A%2F%2F127.0.0.1%2Fl%2Fdashboard",
        ] {
            assert!(body.contains(part), "{part}");
        }
        if body.contains("code=good%2F1") {
            (
                StatusCode::OK,
                axum::Json(json!({ "access_token": "the-access" })),
            )
        } else {
            (StatusCode::BAD_REQUEST, axum::Json(json!({})))
        }
    };
    let connections = async |headers: HeaderMap, Query(query): Query<Vec<(String, String)>>| {
        assert_eq!(headers["authorization"], "Bearer the-access");
        let more = query
            .iter()
            .any(|(name, value)| name == "pageToken" && value == "two");
        axum::Json(if more {
            json!({ "connections": [{ "phoneNumbers": [{ "value": "+4915112345678" }] }] })
        } else {
            json!({ "nextPageToken": "two", "connections": [{
                "names": [{ "displayName": "Benny" }],
                "emailAddresses": [{ "value": "ben@example.com", "type": "home" }],
            }] })
        })
    };
    let app = Router::new()
        .route("/token", routing::post(token))
        .route("/v1/people/me/connections", routing::get(connections))
        .route(
            "/revoke",
            routing::post(async move |body: String| {
                given_back.store(body == "token=the-access", Ordering::SeqCst);
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (address, returned)
}

#[tokio::test]
async fn google_contacts_are_read_once_and_access_is_given_back() {
    let Some(pool) = pool().await else { return };
    let (address, returned) = google().await;
    let contacts = sharely_server::google_contacts::GoogleContacts::new("the-id", "the-secret");
    let app = sharely_server::router(
        sharely_server::AppState::new(pool).with_google_contacts(contacts.unwrap().at(&address)),
    );
    let ann = someone(&app, "ann").await;
    let (_, options) = call(&app, Method::GET, "/v1/auth/options", None, None).await;
    assert_eq!(options["google_client_id"], "the-id");
    let read = |code: &str| {
        json!({ "code": code, "verifier": "the-verifier",
                "redirect_uri": "http://127.0.0.1/l/dashboard" })
    };
    let (status, bad) = post(&app, &ann, "/v1/people/google", read("bad")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    let (status, found) = post(&app, &ann, "/v1/people/google", read("good/1")).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(
        found["contacts"],
        json!([
            { "name": "Benny", "emails": ["ben@example.com"], "phones": [] },
            { "name": "", "emails": [], "phones": ["+4915112345678"] },
        ])
    );
    assert!(returned.load(std::sync::atomic::Ordering::SeqCst));
    let nobody = call(
        &app,
        Method::POST,
        "/v1/people/google",
        None,
        Some(read("good/1")),
    )
    .await;
    assert_eq!(nobody.0, StatusCode::UNAUTHORIZED);
}

/// Appear in a room of the Nearby page: the token there.
async fn nearby(app: &Router, token: Option<&str>, name: &str, room: &str) -> String {
    let body =
        json!({ "name": name, "room": room, "public_key": format!("04{}", "ab".repeat(64)) });
    let (status, value) = call(app, Method::POST, "/v1/nearby", token, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{value}");
    value["token"].as_str().unwrap().to_owned()
}

async fn sees(app: &Router, token: &str) -> Value {
    let body = Some(json!({ "version": "" }));
    let (_, news) = call(app, Method::POST, "/v1/nearby/news", Some(token), body).await;
    news["peers"].clone()
}

#[tokio::test]
async fn a_device_met_nearby_is_named_by_its_account() {
    let Some(app) = app().await else { return };
    let (ann, ben) = (someone(&app, "ann").await, someone(&app, "ben").await);
    let ask = |who: &Someone, ids: Vec<String>| {
        let (app, token) = (app.clone(), who.token.clone());
        async move {
            let body = json!({ "device_ids": ids });
            call(
                &app,
                Method::POST,
                "/v1/people/devices",
                Some(&token),
                Some(body),
            )
            .await
        }
    };
    // Ben's device, one nobody has, and Ann's own, which she need not be told of.
    let unknown = hex(&crypto::random_key()[..16]);
    let (status, found) = ask(&ann, vec![ben.device.clone(), unknown, ann.device.clone()]).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(
        found["people"],
        json!([{ "device_id": ben.device, "user_id": ben.user, "username": ben.name, "avatar": null }])
    );

    // Nothing is told of someone who blocked the asker, or whom the asker blocked.
    let path = format!("/v1/people/{}/block", ann.user);
    let blocked = call(&app, Method::PUT, &path, Some(&ben.token), None).await;
    assert_eq!(blocked.0, StatusCode::NO_CONTENT);
    for (who, device) in [(&ann, &ben.device), (&ben, &ann.device)] {
        assert_eq!(ask(who, vec![device.clone()]).await.1["people"], json!([]));
    }

    assert_eq!(
        ask(&ann, vec!["zz".into()]).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        ask(&ann, vec![ben.device.clone(); 51]).await.0,
        StatusCode::BAD_REQUEST
    );
    let nobody = call(
        &app,
        Method::POST,
        "/v1/people/devices",
        None,
        Some(json!({ "device_ids": [] })),
    )
    .await;
    assert_eq!(nobody.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn nearby_shows_usernames_and_who_is_a_friend() {
    let Some(app) = app().await else { return };
    let (ann, ben) = (someone(&app, "ann").await, someone(&app, "ben").await);
    let room: String = crypto::random_key()[..6]
        .iter()
        .map(|byte| char::from(b'P' + byte % 11))
        .collect();
    let a = nearby(&app, Some(&ann.token), "Chrome", &room).await;
    let b = nearby(&app, Some(&ben.token), "Chrome", &room).await;
    let seen = sees(&app, &a).await;
    assert_eq!(seen[0]["username"], json!(ben.name));
    assert_eq!(seen[0]["friend"], Value::Null);
    assert_eq!(seen[0]["device_id"], Value::Null);

    post(&app, &ann, "/v1/people", json!({ "name": ben.name })).await;
    assert_eq!(sees(&app, &a).await[0]["friend"], "asked");
    assert_eq!(sees(&app, &b).await[0]["friend"], "asks");
    assert_eq!(sees(&app, &b).await[0]["device_id"], Value::Null);
    // Once friends, each learns the other's device, without arriving again.
    let path = format!("/v1/people/{}/accept", ann.user);
    post(&app, &ben, &path, json!({})).await;
    for token in [&a, &b] {
        let seen = sees(&app, token).await;
        assert_eq!(seen.as_array().unwrap().len(), 1);
        assert_eq!(seen[0]["friend"], "friend");
        assert!(seen[0]["device_id"].is_string());
    }

    // Whoever is not signed in has no username, whatever they call themselves.
    delete(&app, &ann, format!("/v1/people/{}", ben.user)).await;
    let guest = nearby(&app, None, &ben.name, &room).await;
    assert_eq!(sees(&app, &guest).await.as_array().unwrap().len(), 2);
    let seen = sees(&app, &a).await;
    let named: Vec<&Value> = seen
        .as_array()
        .unwrap()
        .iter()
        .map(|one| &one["username"])
        .filter(|name| !name.is_null())
        .collect();
    assert_eq!(named, [&json!(ben.name)]);
}
