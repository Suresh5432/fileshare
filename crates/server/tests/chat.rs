//! Chat between friends and in groups (ADR 0017) against a real PostgreSQL. Needs
//! TEST_DATABASE_URL.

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
    device: String,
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
        device: hex(&keys.public().device_id()),
    }
}

async fn post(app: &Router, who: &Someone, path: &str, body: Value) -> (StatusCode, Value) {
    call(app, Method::POST, path, Some(&who.token), Some(body)).await
}

async fn get(app: &Router, who: &Someone, path: &str) -> (StatusCode, Value) {
    call(app, Method::GET, path, Some(&who.token), None).await
}

async fn delete(app: &Router, who: &Someone, path: String) {
    let (status, _) = call(app, Method::DELETE, &path, Some(&who.token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

async fn befriend(app: &Router, a: &Someone, b: &Someone) {
    post(app, a, "/v1/people", json!({ "name": b.name })).await;
    let path = format!("/v1/people/{}/accept", a.user);
    assert_eq!(
        post(app, b, &path, json!({})).await.0,
        StatusCode::NO_CONTENT
    );
}

/// Write to `place`, such as `("friend", id)`.
async fn write(
    app: &Router,
    who: &Someone,
    place: (&str, &str),
    text: &str,
) -> (StatusCode, Value) {
    let id = hex(&crypto::random_key()[..16]);
    let body =
        json!({ place.0: place.1, "message_id": id, "header": "01", "body": hex(text.as_bytes()) });
    post(app, who, "/v1/chat/messages", body).await
}

async fn read(app: &Router, who: &Someone, place: (&str, &str)) -> Vec<String> {
    let path = format!("/v1/chat/messages?{}={}", place.0, place.1);
    let (status, page) = get(app, who, &path).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let bodies = page["messages"].as_array().unwrap().iter();
    bodies
        .map(|one| {
            let bytes = sharely_server::accounts::unhex(one["body"].as_str().unwrap()).unwrap();
            String::from_utf8(bytes).unwrap()
        })
        .collect()
}

async fn unread(app: &Router, who: &Someone) -> i64 {
    let (_, chats) = get(app, who, "/v1/chat").await;
    let chats = chats["chats"].as_array().unwrap();
    chats
        .iter()
        .map(|one| one["unread"].as_i64().unwrap())
        .sum()
}

#[tokio::test]
async fn friends_write_to_each_other_until_one_ends_it() {
    let Some(app) = app().await else { return };
    let (ann, ben, eve) = (
        someone(&app, "ann").await,
        someone(&app, "ben").await,
        someone(&app, "eve").await,
    );
    // Only friends can write.
    let to_ben = ("friend", ben.user.as_str());
    assert_eq!(
        write(&app, &ann, to_ben, "early").await.0,
        StatusCode::NOT_FOUND
    );
    befriend(&app, &ann, &ben).await;
    let to_ann = ("friend", ann.user.as_str());
    assert_eq!(write(&app, &ann, to_ben, "hi").await.0, StatusCode::CREATED);
    let (_, sent) = write(&app, &ben, to_ann, "hello").await;
    assert_eq!(read(&app, &ann, to_ben).await, ["hi", "hello"]);
    assert_eq!(read(&app, &ben, to_ann).await, ["hi", "hello"]);
    // Nobody else reads them, and eve's own chats stay empty.
    let path = format!("/v1/chat/messages?friend={}", ann.user);
    assert_eq!(get(&app, &eve, &path).await.0, StatusCode::NOT_FOUND);
    assert_eq!(unread(&app, &eve).await, 0);

    // One's own message is not unread.
    assert_eq!(unread(&app, &ann).await, 1);
    let seen = json!({ "friend": ben.user, "id": sent["id"] });
    assert_eq!(
        post(&app, &ann, "/v1/chat/read", seen).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(unread(&app, &ann).await, 0);
    // Reading past the end does not hide what comes later.
    let far = json!({ "friend": ben.user, "id": i64::MAX });
    post(&app, &ann, "/v1/chat/read", far).await;
    write(&app, &ben, to_ann, "again").await;
    assert_eq!(unread(&app, &ann).await, 1);

    // The end of the friendship is the end of the chat.
    delete(&app, &ann, format!("/v1/people/{}", ben.user)).await;
    assert_eq!(
        write(&app, &ben, to_ann, "late").await.0,
        StatusCode::NOT_FOUND
    );
    befriend(&app, &ann, &ben).await;
    assert_eq!(read(&app, &ann, to_ben).await, Vec::<String>::new());
}

#[tokio::test]
async fn a_group_reads_from_when_each_joined() {
    let Some(app) = app().await else { return };
    let (ann, ben, cat) = (
        someone(&app, "ann").await,
        someone(&app, "ben").await,
        someone(&app, "cat").await,
    );
    befriend(&app, &ann, &ben).await;
    befriend(&app, &ann, &cat).await;
    let new = json!({ "name": "Trip", "members": [ben.user, cat.user] });
    let (_, made) = post(&app, &ann, "/v1/groups", new).await;
    let id = made["group_id"].as_str().unwrap();
    let (group, join) = (("group", id), format!("/v1/groups/{id}/accept"));
    // An invitation alone lets nobody in.
    assert_eq!(
        write(&app, &ben, group, "early").await.0,
        StatusCode::NOT_FOUND
    );
    post(&app, &ben, &join, json!({})).await;
    write(&app, &ann, group, "one").await;
    post(&app, &cat, &join, json!({})).await;
    write(&app, &ben, group, "two").await;
    assert_eq!(read(&app, &ann, group).await, ["one", "two"]);
    assert_eq!(read(&app, &ben, group).await, ["one", "two"]);
    assert_eq!(read(&app, &cat, group).await, ["two"]);
    assert_eq!(unread(&app, &cat).await, 1);
    // Joining again changes nothing.
    post(&app, &ben, &join, json!({})).await;
    assert_eq!(read(&app, &ben, group).await, ["one", "two"]);
    // Whoever left reads no more.
    delete(&app, &cat, format!("/v1/groups/{id}/members/{}", cat.user)).await;
    let path = format!("/v1/chat/messages?group={id}");
    assert_eq!(get(&app, &cat, &path).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn news_comes_at_once_and_pages_go_back() {
    let Some(app) = app().await else { return };
    let (ann, ben) = (someone(&app, "ann").await, someone(&app, "ben").await);
    befriend(&app, &ann, &ben).await;
    let to_ben = ("friend", ben.user.as_str());
    let (_, first) = write(&app, &ann, to_ben, "0").await;
    let path = format!("/v1/chat/news?after={}", first["id"]);
    let begun = std::time::Instant::now();
    let (news, _) = tokio::join!(get(&app, &ben, &path), async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        write(&app, &ann, to_ben, "1").await
    });
    assert!(news.1["newest"].as_i64() > first["id"].as_i64());
    assert!(begun.elapsed().as_secs() < 10);

    for number in 2..45 {
        write(&app, &ann, to_ben, &number.to_string()).await;
    }
    let path = format!("/v1/chat/messages?friend={}", ann.user);
    let (_, page) = get(&app, &ben, &path).await;
    assert_eq!(page["messages"].as_array().unwrap().len(), 40);
    // The list of chats has the newest one of them.
    let (_, listed) = get(&app, &ben, "/v1/chat").await;
    assert_eq!(listed["chats"][0]["last"], page["messages"][39]);
    assert_eq!(page["more"], true);
    let oldest = page["messages"][0]["id"].as_i64().unwrap();
    let (_, page) = get(&app, &ben, &format!("{path}&before={oldest}")).await;
    assert_eq!(page["messages"].as_array().unwrap().len(), 5);
    assert_eq!(page["more"], false);

    let long = "x".repeat(24 * 1024 + 1);
    assert_eq!(
        write(&app, &ann, to_ben, &long).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn signals_reach_one_device_of_a_friend_once() {
    let Some(app) = app().await else { return };
    let (ann, ben, eve) = (
        someone(&app, "ann").await,
        someone(&app, "ben").await,
        someone(&app, "eve").await,
    );
    befriend(&app, &ann, &ben).await;
    let signal = |friend: &Someone, device: &Someone| json!({ "friend": friend.user, "device": device.device, "message_id": hex(&[7; 16]), "header": "01", "body": "02" });
    let path = "/v1/chat/signals";
    assert_eq!(
        post(&app, &ann, path, signal(&ben, &ben)).await.0,
        StatusCode::NO_CONTENT
    );
    // Neither someone else's device nor someone who is no friend.
    assert_eq!(
        post(&app, &ann, path, signal(&ben, &eve)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post(&app, &eve, path, signal(&ben, &ben)).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, news) = get(&app, &ben, "/v1/chat/news").await;
    assert_eq!(news["signals"].as_array().unwrap().len(), 1);
    assert_eq!(news["signals"][0]["sender"], json!(ann.user));
    // It was handed over: the next look waits for something else.
    let next = get(&app, &ben, "/v1/chat/news");
    let waited = tokio::time::timeout(std::time::Duration::from_secs(2), next).await;
    assert!(waited.is_err());
}
