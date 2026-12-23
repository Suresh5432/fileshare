//! The desktop app's commands, as its screens call them. Set TEST_DATABASE_URL to run
//! the part that needs a server; without it that test prints a note and passes.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sharely_desktop::Desktop;
use sharely_ffi::{KeyStore, SharelyError};

/// Stands in for the system's key store: sealed bytes are recognisably not the seed.
struct TestKeyStore;

impl KeyStore for TestKeyStore {
    fn seal(&self, plaintext: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
        Ok(plaintext.iter().map(|byte| byte ^ 0x5a).collect())
    }

    fn unseal(&self, sealed: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
        self.seal(sealed)
    }
}

struct Computer {
    app: Desktop,
    folder: PathBuf,
}

impl Computer {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("sharely-desktop-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        Self {
            app: open(&folder, name),
            folder,
        }
    }

    fn call(&self, command: &str, args: Value) -> Value {
        self.app
            .call(command, &args)
            .unwrap_or_else(|error| panic!("{command}: {error:?}"))
    }

    fn fails(&self, command: &str, args: Value) -> String {
        match self.app.call(command, &args) {
            Ok(value) => panic!("{command} gave {value}"),
            Err(error) => error.message,
        }
    }

    fn file(&self, name: &str, contents: &[u8]) -> String {
        let path = self.folder.join(name);
        std::fs::write(&path, contents).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn open(folder: &Path, name: &str) -> Desktop {
    Desktop::open(
        &folder.join("data"),
        &folder.join("downloads"),
        name,
        Arc::new(TestKeyStore),
    )
    .unwrap()
}

fn read(reply: &Value) -> Vec<u8> {
    std::fs::read(reply["path"].as_str().expect("a path")).unwrap()
}

#[test]
fn settings_and_the_device_survive_a_restart() {
    let mac = Computer::new("mac");
    let before = mac.call("status", json!({}));
    assert_eq!(before["device"]["name"], "mac");
    assert_eq!(before["account"], Value::Null);
    assert_eq!(before["settings"]["knownOnly"], true, "the safe default");

    let refused = mac.fails("set_server", json!({ "url": "http://example.org" }));
    assert!(refused.contains("only for localhost"), "{refused}");
    assert_eq!(
        mac.fails("set_server", json!({ "url": " " })),
        "Enter the server's address."
    );
    mac.call("set_server", json!({ "url": "http://127.0.0.1:9" }));
    mac.call("set_known_only", json!({ "knownOnly": false }));
    mac.fails(
        "set_downloads",
        json!({ "folder": mac.folder.join("nowhere") }),
    );
    mac.call("set_downloads", json!({ "folder": mac.folder }));

    let after = open(&mac.folder, "renamed")
        .call("status", &json!({}))
        .unwrap();
    assert_eq!(
        after["device"]["fingerprint"],
        before["device"]["fingerprint"]
    );
    assert_eq!(after["settings"]["serverUrl"], "http://127.0.0.1:9");
    assert_eq!(after["settings"]["knownOnly"], false);
    assert_eq!(after["settings"]["downloads"], json!(mac.folder));

    // A damaged settings file does not keep the app from opening.
    std::fs::write(mac.folder.join("data/settings.json"), "{").unwrap();
    open(&mac.folder, "mac");
}

#[test]
fn bad_calls_are_refused_with_a_reason() {
    let pc = Computer::new("bad");
    assert!(pc.fails("format_disk", json!({})).contains("format_disk"));
    assert!(pc.fails("note_text", json!({ "id": "xyz" })).contains("id"));
    assert!(pc.fails("set_known_only", json!({})).contains("knownOnly"));
    let folder = json!({ "path": pc.folder, "to": "own" });
    assert!(
        pc.fails("send_mailbox", folder)
            .contains("Folders cannot be sent")
    );
    let contact = json!({ "name": "Ana", "code": "abcd", "verified": false });
    assert!(
        pc.fails("add_contact", contact)
            .contains("not an account ID")
    );
    pc.fails("join_request", json!({ "user": "00" }));
    let offline = pc.app.call("usage", &json!({})).unwrap_err();
    assert!(!offline.message.is_empty());
}

#[test]
fn only_received_files_are_shown_in_the_file_manager() {
    let pc = Computer::new("reveal");
    let downloads = pc.folder.join("downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::write(downloads.join("a.txt"), "a").unwrap();
    assert!(pc.app.may_reveal(&downloads.join("a.txt")));
    assert!(!pc.app.may_reveal(&downloads.join("missing.txt")));
    assert!(!pc.app.may_reveal(&downloads.join("../data/settings.json")));
    assert!(!pc.app.may_reveal(Path::new("/")));
}

/// Held by tests that receive nearby, which would otherwise find each other.
fn nearby() -> std::sync::MutexGuard<'static, ()> {
    static NEARBY: Mutex<()> = Mutex::new(());
    NEARBY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waiting for a sender must not hold up the rest of the app.
#[test]
fn the_app_stays_usable_while_it_waits_for_a_sender() {
    let _alone = nearby();
    let pc = Computer::new("waiting");
    let other_key = Computer::new("other").call("status", json!({}))["device"]["key"].clone();
    std::thread::scope(|scope| {
        let receive = scope.spawn(|| {
            pc.app
                .call("receive_nearby", &json!({ "transfer": "wait" }))
        });
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        let contact = json!({ "name": "Ana", "code": other_key, "verified": true });
        pc.call("add_contact", contact);
        assert_eq!(pc.call("contacts", json!({}))[0]["name"], "Ana");
        let progress = pc.call("transfer", json!({ "transfer": "wait" }));
        assert_eq!(progress, Value::Null);
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "{:?}",
            started.elapsed()
        );
        assert!(!receive.is_finished(), "still waiting");
        let again = pc.fails("receive_nearby", json!({ "transfer": "wait" }));
        assert!(again.contains("already"));

        pc.call("cancel_transfer", json!({ "transfer": "wait" }));
        let failure = receive.join().unwrap().unwrap_err();
        assert_eq!(failure.kind, "cancelled");
    });
}

/// Starts the server on its own runtime; dropping the runtime stops it.
fn start_server() -> Option<(tokio::runtime::Runtime, String)> {
    let Ok(database_url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL not set; skipping server integration test");
        return None;
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let url = runtime.block_on(async {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(5)
            .connect(&database_url)
            .await
            .expect("connect to TEST_DATABASE_URL");
        sharely_server::migrate(&pool)
            .await
            .expect("migrations apply");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let blobs = sharely_server::blobs::BlobStore::from_env().expect("SHARELY_S3_*");
        let app =
            sharely_server::router(sharely_server::AppState::new(pool).with_blob_store(blobs));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    });
    Some((runtime, url))
}

#[test]
fn two_computers_share_an_account() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let (mac, pc) = (Computer::new("studio"), Computer::new("office"));
    for computer in [&mac, &pc] {
        computer.call("set_server", json!({ "url": url }));
    }

    // Join by request, checked by fingerprint.
    let user = mac.call("create_account", json!({}))["user"].clone();
    let request = pc.call("join_request", json!({ "user": user }));
    let asked = mac.call("describe_request", json!({ "request": request }));
    let shown = pc.call("status", json!({}));
    assert_eq!(asked["fingerprint"], shown["device"]["fingerprint"]);
    assert_eq!(asked["name"], "office");
    mac.call("approve_request", json!({ "request": request }));
    let joined = pc.call("join_account", json!({ "user": user }));
    assert_eq!(joined["devices"].as_array().unwrap().len(), 2);
    assert_eq!(pc.call("check_account", json!({})), "active");

    // A file through the mailbox.
    let contents: Vec<u8> = (0..2_500_000u32).map(|n| (n % 251) as u8).collect();
    let report = mac.file("report.pdf", &contents);
    let sent = mac.call("send_mailbox", json!({ "path": report, "to": "own" }));
    assert_eq!(sent["devices"], 1);
    let inbox = pc.call("inbox", json!({}));
    assert_eq!(inbox[0]["from"], "studio");
    let received = pc.call(
        "receive_mailbox",
        json!({ "share": inbox[0]["share"], "transfer": "one" }),
    );
    assert_eq!(received["fileName"], "report.pdf");
    assert_eq!(read(&received), contents);
    assert!(
        pc.app
            .may_reveal(Path::new(received["path"].as_str().unwrap()))
    );
    assert_eq!(pc.call("inbox", json!({})), json!([]));
    let history = pc.call("history", json!({}));
    assert_eq!(history[0]["fileName"], "report.pdf");
    assert_eq!(history[0]["sent"], false);
    assert_eq!(history[0]["succeeded"], true);

    // A link, opened on the other computer, then revoked.
    let link = mac.call(
        "create_link",
        json!({ "path": report, "days": 1, "downloads": 3 }),
    );
    assert_eq!(link["maxDownloads"], 3);
    let opened = pc.call("open_link", json!({ "url": link["url"] }));
    assert_eq!(read(&opened), contents);
    assert_ne!(opened["path"], received["path"], "nothing overwritten");
    mac.call("delete_link", json!({ "id": link["id"] }));
    assert_eq!(mac.call("links", json!({})), json!([]));

    // The clipboard, once both sides turned it on.
    mac.fails("send_clipboard", json!({ "text": "hello" }));
    for computer in [&mac, &pc] {
        computer.call("set_clipboard", json!({ "enabled": true }));
    }
    mac.call("send_clipboard", json!({ "text": "héllo" }));
    assert_eq!(pc.call("receive_clipboard", json!({ "wait": 5 })), "héllo");

    // A note and a folder.
    let note = mac.call("create_note", json!({ "title": "List" }));
    mac.call(
        "save_note",
        json!({ "id": note, "base": "", "text": "milk" }),
    );
    let folder = mac.call("create_folder", json!({ "title": "Trip" }));
    mac.call("add_folder_file", json!({ "id": folder, "path": report }));
    mac.call("sync", json!({}));
    let changed = pc.call("sync", json!({}))["changed"].clone();
    assert!(changed.as_array().unwrap().contains(&note));
    assert_eq!(
        pc.call("notes", json!({})),
        json!([{ "id": note, "title": "List" }])
    );
    assert_eq!(pc.call("note_text", json!({ "id": note })), "milk");
    // Both typed: what arrives while one is typing is not lost when it saves.
    let typed = json!({ "id": note, "base": "milk", "text": "milk, tea" });
    pc.call("save_note", typed);
    pc.call("sync", json!({}));
    mac.call("sync", json!({}));
    let typed = json!({ "id": note, "base": "milk", "text": "2 milk" });
    assert_eq!(mac.call("save_note", typed), "2 milk, tea");
    assert_eq!(pc.call("folders", json!({}))[0]["title"], "Trip");
    let files = pc.call("folder_files", json!({ "id": folder }));
    assert_eq!(files[0]["path"], "report.pdf");
    let mut paths = Vec::new();
    for _ in 0..2 {
        let saved = pc.call(
            "save_folder_file",
            json!({ "id": folder, "file": "report.pdf" }),
        );
        assert_eq!(read(&saved), contents);
        paths.push(saved["path"].clone());
    }
    assert_ne!(paths[0], paths[1]);
    pc.call(
        "remove_folder_file",
        json!({ "id": folder, "file": "report.pdf" }),
    );
    assert_eq!(pc.call("folder_files", json!({ "id": folder })), json!([]));

    // Someone else, as a contact and in a group.
    let friend = Computer::new("friend");
    friend.call("set_server", json!({ "url": url }));
    let friend_user = friend.call("create_account", json!({}))["user"].clone();
    let ana = mac.call(
        "add_contact",
        json!({ "name": "Ana", "code": friend_user, "verified": false }),
    );
    assert_eq!(ana["isAccount"], true);
    let ana = mac.call(
        "rename_contact",
        json!({ "id": ana["id"], "name": "Ana P" }),
    );
    assert_eq!(mac.call("contacts", json!({}))[0]["name"], "Ana P");
    mac.fails("create_group", json!({ "name": "All", "contacts": [] }));
    mac.call(
        "create_group",
        json!({ "name": "All", "contacts": [ana["id"]] }),
    );
    let group = mac.call("groups", json!({}))[0].clone();
    assert_eq!(group["size"], 1);
    mac.call(
        "send_mailbox",
        json!({ "path": report, "to": "group", "id": group["id"] }),
    );
    assert_eq!(friend.call("inbox", json!({})).as_array().unwrap().len(), 1);

    assert_eq!(mac.call("usage", json!({})).as_array().unwrap().len(), 3);
    assert_eq!(mac.call("plan", json!({}))["cardCheckout"], false);

    // Removed from the account, then told why.
    let devices = mac.call("status", json!({}))["account"]["devices"].clone();
    let office = devices
        .as_array()
        .unwrap()
        .iter()
        .find(|device| device["name"] == "office")
        .unwrap();
    mac.call("revoke_device", json!({ "device": office["id"] }));
    assert_eq!(pc.call("check_account", json!({})), "removed");
    assert_eq!(pc.call("status", json!({}))["left"], "removed");
    pc.call("dismiss_notice", json!({}));
    assert_eq!(pc.call("status", json!({}))["left"], "none");
    mac.call("delete_account", json!({}));
    friend.call("delete_account", json!({}));
}

/// Over the network this computer is on; machines without multicast skip it.
#[test]
fn a_file_goes_straight_to_a_nearby_computer() {
    let _alone = nearby();
    let (mac, pc) = (Computer::new("near-mac"), Computer::new("near-pc"));
    let photo = mac.file("photo.jpg", &[9; 300_000]);
    pc.call("set_known_only", json!({ "knownOnly": false }));
    std::thread::scope(|scope| {
        let receive = scope.spawn(|| {
            pc.app
                .call("receive_nearby", &json!({ "transfer": "near" }))
        });
        let peers = (0..5).find_map(|_| {
            let peers = mac.app.call("peers", &json!({})).ok()?;
            peers.as_array().filter(|peers| !peers.is_empty()).cloned()
        });
        // Other devices may be receiving on a real network: send only if ours is the
        // only one.
        let Some([peer]) = peers.as_deref() else {
            eprintln!("nearby discovery found {peers:?}; skipping");
            pc.call("cancel_transfer", json!({ "transfer": "near" }));
            let _ = receive.join();
            return;
        };
        let send = json!({ "path": photo, "address": peer["address"], "to": "anyone" });
        let sent = mac.call("send_nearby", send);
        let received = receive.join().unwrap().unwrap();
        assert_eq!(received["fileName"], "photo.jpg");
        assert_eq!(read(&received), [9; 300_000]);

        // Each can keep the other as a contact, whichever side it was on.
        for (computer, summary) in [(&mac, &sent), (&pc, &received)] {
            let saved = computer.call(
                "save_peer",
                json!({ "device": summary["device"], "name": "Desk" }),
            );
            assert_eq!(
                saved["verification"],
                computer.call("contacts", json!({}))[0]["verification"]
            );
        }
    });
}
