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
