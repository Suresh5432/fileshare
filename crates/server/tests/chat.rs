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

/// How far others have read the only chat of `who`.
async fn seen(app: &Router, who: &Someone) -> i64 {
    let (_, chats) = get(app, who, "/v1/chat").await;
    chats["chats"][0]["seen"].as_i64().unwrap()
}

async fn show(app: &Router, who: &Someone, what: &str, on: bool) {
    let body = Some(json!({ what: on }));
    let (status, _) = call(app, Method::PUT, "/v1/chat/shown", Some(&who.token), body).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_friend_sees_what_was_read_unless_one_of_them_hides_it() {
    let Some(app) = app().await else { return };
    let (ann, ben) = (someone(&app, "ann").await, someone(&app, "ben").await);
    befriend(&app, &ann, &ben).await;
    let (_, sent) = write(&app, &ann, ("friend", &ben.user), "hi").await;
    let id = sent["id"].as_i64().unwrap();
    assert_eq!(seen(&app, &ann).await, 0);
    let (_, news) = get(&app, &ann, "/v1/chat/news?after=0&mark=").await;
    let mark = news["mark"].as_str().unwrap();

    // Who waits for news hears at once that it was read.
    let path = format!("/v1/chat/news?after={id}&mark={mark}");
    let begun = std::time::Instant::now();
    let ((_, news), _) = tokio::join!(get(&app, &ann, &path), async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let read = json!({ "friend": ann.user, "id": id });
        post(&app, &ben, "/v1/chat/read", read).await
    });
    assert_ne!(news["mark"], mark);
    assert!(begun.elapsed().as_secs() < 10);
    assert_eq!(seen(&app, &ann).await, id);
    // Ann's own reading is not Ben's to be mistaken for.
    assert_eq!(seen(&app, &ben).await, 0);

    for who in [&ann, &ben] {
        show(&app, who, "seen", false).await;
        assert_eq!(seen(&app, &ann).await, 0);
        show(&app, who, "seen", true).await;
        assert_eq!(seen(&app, &ann).await, id);
    }
}

#[tokio::test]
async fn a_group_has_seen_it_once_everyone_who_joined_has() {
    let Some(app) = app().await else { return };
    let (ann, ben, cat) = (
        someone(&app, "ann").await,
        someone(&app, "ben").await,
        someone(&app, "cat").await,
    );
    befriend(&app, &ann, &ben).await;
    befriend(&app, &ann, &cat).await;
    let body = json!({ "name": "Choir", "members": [ben.user, cat.user] });
    let (_, made) = post(&app, &ann, "/v1/groups", body).await;
    let group = made["group_id"].as_str().unwrap();
    let in_group = async || {
        let (_, chats) = get(&app, &ann, "/v1/chat").await;
        let chats = chats["chats"].as_array().unwrap().clone();
        let one = chats.iter().find(|one| one["group"] == json!(group));
        one.unwrap()["seen"].as_i64().unwrap()
    };
    let join = format!("/v1/groups/{group}/accept");
    post(&app, &ben, &join, json!({})).await;
    post(&app, &cat, &join, json!({})).await;
    let (_, sent) = write(&app, &ann, ("group", group), "six o'clock").await;
    let id = sent["id"].as_i64().unwrap();
    let read = json!({ "group": group, "id": id });
    post(&app, &ben, "/v1/chat/read", read.clone()).await;
    assert!(in_group().await < id);
    post(&app, &cat, "/v1/chat/read", read).await;
    assert_eq!(in_group().await, id);
}

#[tokio::test]
async fn friends_see_who_is_online_and_when_they_last_were() {
    let Some(app) = app().await else { return };
    let (ann, ben) = (someone(&app, "ann").await, someone(&app, "ben").await);
    befriend(&app, &ann, &ben).await;
    let look = async || {
        let (_, chats) = get(&app, &ann, "/v1/chat").await;
        let one = &chats["chats"][0];
        (one["online"] == json!(true), one["last_online"].as_i64())
    };
    let here = async |on: bool| {
        let (status, _) = post(&app, &ben, "/v1/chat/here", json!({ "here": on })).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    };
    assert_eq!(look().await, (false, None));

    // Who waits for news hears at once that a friend came online.
    let (_, news) = get(&app, &ann, "/v1/chat/news?after=0&mark=").await;
    let path = format!(
        "/v1/chat/news?after=0&mark={}",
        news["mark"].as_str().unwrap()
    );
    let begun = std::time::Instant::now();
    let ((_, later), _) = tokio::join!(get(&app, &ann, &path), async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        here(true).await;
    });
    assert_ne!(later["mark"], news["mark"]);
    assert!(begun.elapsed().as_secs() < 10);
    let (online, last) = look().await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    assert!(online && (now - last.unwrap()).abs() < 60);
    here(false).await;
    let (online, last) = look().await;
    assert!(!online && last.is_some());

    // Hidden by either of them, it is hidden from both.
    here(true).await;
    for who in [&ann, &ben] {
        show(&app, who, "online", false).await;
        assert_eq!(look().await, (false, None));
        show(&app, who, "online", true).await;
        assert!(look().await.0);
    }
}

#[tokio::test]
async fn messages_are_edited_deleted_and_reacted_to() {
    let Some(app) = app().await else { return };
    let (ann, ben, eve) = (
        someone(&app, "ann").await,
        someone(&app, "ben").await,
        someone(&app, "eve").await,
    );
    befriend(&app, &ann, &ben).await;
    let (to_ann, to_ben) = (("friend", ann.user.as_str()), ("friend", ben.user.as_str()));
    let page = async |who: &Someone, place: (&str, &str)| {
        let path = format!("/v1/chat/messages?{}={}", place.0, place.1);
        get(&app, who, &path).await.1["messages"].clone()
    };
    let seal = |text: &str| json!({ "message_id": hex(&crypto::random_key()[..16]), "header": "01", "body": hex(text.as_bytes()) });
    let ask = async |who: &Someone, method: Method, path: &str, body: Option<Value>| {
        call(&app, method, path, Some(&who.token), body).await.0
    };
    let mark = async |who: &Someone| {
        let news = get(&app, who, "/v1/chat/news?after=0&mark=x").await.1;
        news["mark"].as_str().unwrap().to_owned()
    };
    for text in ["helo", "second"] {
        write(&app, &ann, to_ben, text).await;
    }
    let first = page(&ben, to_ann).await[0].clone();
    let path = format!(
        "/v1/chat/messages/{}",
        first["message_id"].as_str().unwrap()
    );
    assert_eq!(first["seal_id"], Value::Null);

    // Only who wrote it edits it, and the other's page hears of it.
    let before = mark(&ben).await;
    let refused = ask(&ben, Method::PUT, &path, Some(seal("no"))).await;
    assert_eq!(refused, StatusCode::FORBIDDEN);
    let stranger = ask(&eve, Method::PUT, &path, Some(seal("no"))).await;
    assert_eq!(stranger, StatusCode::NOT_FOUND);
    let edit = seal("hello");
    let edited = ask(&ann, Method::PUT, &path, Some(edit.clone())).await;
    assert_eq!(edited, StatusCode::NO_CONTENT);
    assert_eq!(read(&app, &ben, to_ann).await, ["hello", "second"]);
    let now = page(&ben, to_ann).await[0].clone();
    assert_eq!(now["seal_id"], edit["message_id"]);
    assert_eq!(now["message_id"], first["message_id"]);
    assert_ne!(mark(&ben).await, before);

    // One reaction each.
    let reaction = format!("{path}/reaction");
    for emoji in ["a", "b"] {
        let reacted = ask(&ben, Method::PUT, &reaction, Some(seal(emoji))).await;
        assert_eq!(reacted, StatusCode::NO_CONTENT);
    }
    let stranger = ask(&eve, Method::PUT, &reaction, Some(seal("c"))).await;
    assert_eq!(stranger, StatusCode::NOT_FOUND);
    let reactions = page(&ann, to_ben).await[0]["reactions"].clone();
    assert_eq!(reactions.as_array().unwrap().len(), 1);
    assert_eq!(reactions[0]["sender"], ben.user);
    assert_eq!(reactions[0]["body"], hex(b"b"));
    ask(&ben, Method::DELETE, &reaction, None).await;
    assert_eq!(page(&ann, to_ben).await[0]["reactions"], json!([]));
    ask(&ben, Method::PUT, &reaction, Some(seal("a"))).await;

    // Deleted by the reader, it is gone for them only; by the writer, for everyone.
    let everyone = format!("{path}?everyone=true");
    assert_eq!(
        ask(&ben, Method::DELETE, &everyone, None).await,
        StatusCode::FORBIDDEN
    );
    let second = page(&ben, to_ann).await[1]["message_id"].clone();
    let second = format!("/v1/chat/messages/{}", second.as_str().unwrap());
    assert_eq!(unread(&app, &ben).await, 2);
    ask(&ben, Method::DELETE, &second, None).await;
    assert_eq!(unread(&app, &ben).await, 1);
    assert_eq!(read(&app, &ben, to_ann).await, ["hello"]);
    assert_eq!(read(&app, &ann, to_ben).await, ["hello", "second"]);
    let deleted = ask(&ann, Method::DELETE, &everyone, None).await;
    assert_eq!(deleted, StatusCode::NO_CONTENT);
    let left = page(&ben, to_ann).await[0].clone();
    assert_eq!(left["deleted"], true);
    assert_eq!(left["body"], "");
    assert_eq!(left["reactions"], json!([]));
    assert_eq!(unread(&app, &ben).await, 0);
    for (method, path) in [(Method::PUT, &path), (Method::PUT, &reaction)] {
        let late = ask(&ann, method, path, Some(seal("late"))).await;
        assert_eq!(late, StatusCode::NOT_FOUND);
    }

    // A cleared chat is empty for who cleared it, until something new comes.
    let cleared = post(&app, &ann, "/v1/chat/clear", json!({ "friend": ben.user })).await;
    assert_eq!(cleared.0, StatusCode::NO_CONTENT);
    assert!(read(&app, &ann, to_ben).await.is_empty());
    assert_eq!(page(&ben, to_ann).await.as_array().unwrap().len(), 1);
    write(&app, &ben, to_ann, "new").await;
    assert_eq!(read(&app, &ann, to_ben).await, ["new"]);
}

/// How often a phone was woken, or is about to be, to look at its chats.
async fn woken(pool: &sqlx::PgPool, who: &Someone) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM push_notifications
         WHERE kind = 'chat' AND payload = '{}' AND device_id = decode($1, 'hex')",
    )
    .bind(&who.device)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn phones_are_woken_for_requests_messages_and_invitations() {
    let (Some(app), Some(pool)) = (app().await, pool().await) else {
        return;
    };
    let (ann, ben) = (someone(&app, "ann").await, someone(&app, "ben").await);
    let phone = json!({ "platform": "fcm", "token": format!("token-{}", ben.device) });
    let (status, said) = call(
        &app,
        Method::PUT,
        "/v1/push/registration",
        Some(&ben.token),
        Some(phone),
    )
    .await;
    assert!(status.is_success(), "{said}");
    let delivered = async || {
        sqlx::query(
            "UPDATE push_notifications SET delivered_at = now() WHERE device_id = decode($1, 'hex')",
        )
        .bind(&ben.device)
        .execute(&pool)
        .await
        .unwrap();
    };

    befriend(&app, &ann, &ben).await;
    assert_eq!(woken(&pool, &ben).await, 1);
    // One is enough while it is on its way.
    write(&app, &ann, ("friend", &ben.user), "one").await;
    assert_eq!(woken(&pool, &ben).await, 1);
    delivered().await;
    write(&app, &ann, ("friend", &ben.user), "two").await;
    assert_eq!(woken(&pool, &ben).await, 2);
    delivered().await;
    let group =
        json!({ "name": "Trip", "members": [ben.user], "public": false, "admin_only": false });
    let (status, said) = post(&app, &ann, "/v1/groups", group).await;
    assert_eq!(status, StatusCode::CREATED, "{said}");
    assert_eq!(woken(&pool, &ben).await, 3);
    delivered().await;

    // Not the writer's own phones, nor one that is signed out.
    write(&app, &ben, ("friend", &ann.user), "three").await;
    assert_eq!(woken(&pool, &ben).await, 3);
    assert_eq!(woken(&pool, &ann).await, 0);
    let (status, _) = post(&app, &ben, "/v1/login/park", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    write(&app, &ann, ("friend", &ben.user), "four").await;
    assert_eq!(woken(&pool, &ben).await, 3);
}
