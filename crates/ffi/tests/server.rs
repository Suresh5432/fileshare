//! The facade's server methods against the real server and a real PostgreSQL.
//!
//! Set TEST_DATABASE_URL to run; without it the test prints a note and passes.

use sharely_ffi::{SharelyClient, SharelyError};
use sharely_server::{AppState, migrate, router};
use sqlx::postgres::PgPoolOptions;

fn database(name: &str) -> String {
    let directory =
        std::env::temp_dir().join(format!("sharely-ffi-server-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
        .join("client.sqlite")
        .to_string_lossy()
        .into_owned()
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
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect(&database_url)
            .await
            .expect("connect to TEST_DATABASE_URL");
        migrate(&pool).await.expect("migrations apply");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = router(AppState::new(pool));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    });
    Some((runtime, url))
}

#[test]
fn account_is_created_registered_and_reused() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };

    let path = database("phone");
    let client = SharelyClient::new(path.clone()).unwrap();

    // Server methods need a server, and an https one unless it is local.
    assert!(matches!(client.sign_in(), Err(SharelyError::Operation(_))));
    assert!(client.connect_server("http://example.org".into()).is_err());

    // With the server down, the account is still created locally and the failure
    // is reported as a network error.
    let dead_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    client
        .connect_server(format!("http://127.0.0.1:{dead_port}"))
        .unwrap();
    assert!(matches!(
        client.create_account(),
        Err(SharelyError::Network(_))
    ));
    let local = client.own_account().unwrap().expect("saved locally");

    // The retry registers that same account.
    client.connect_server(url.clone()).unwrap();
    let account = client.create_account().unwrap();
    assert_eq!(account.user_id, local.user_id);
    assert_eq!(account.devices.len(), 1);
    assert!(account.devices[0].is_this_device);

    // Calling it again adopts what the server holds.
    assert_eq!(client.create_account().unwrap().user_id, account.user_id);

    client.sign_in().unwrap();
    let entitlement = client.fetch_entitlement().unwrap();
    assert_eq!(entitlement.plan_id, "free");
    let account_id: String = account
        .user_id
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let cached = client.get_entitlement(account_id).unwrap().unwrap();
    assert_eq!(cached.mailbox_quota_bytes, entitlement.mailbox_quota_bytes);

    // After a restart the same device signs in to the same account.
    drop(client);
    let client = SharelyClient::new(path).unwrap();
    client.connect_server(url.clone()).unwrap();
    assert_eq!(client.refresh_account().unwrap().user_id, account.user_id);
    client.fetch_entitlement().unwrap();

    // A device with no account is told so.
    let stranger = SharelyClient::new(database("stranger")).unwrap();
    stranger.connect_server(url).unwrap();
    assert!(matches!(
        stranger.fetch_entitlement(),
        Err(SharelyError::Operation(_))
    ));
    assert!(stranger.sign_in().is_err());
}

fn registered(name: &str, url: &str) -> std::sync::Arc<SharelyClient> {
    let client = SharelyClient::new(database(name)).unwrap();
    client.connect_server(url.into()).unwrap();
    client.create_account().unwrap();
    client
}

fn add_as_contact(of: &SharelyClient, who: &SharelyClient, name: &str) -> Vec<u8> {
    of.add_contact(name.into(), who.device_info().public_key, true)
        .unwrap()
        .contact_id
}

#[test]
fn a_file_reaches_an_offline_contact_through_the_mailbox() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice = registered("alice-mailbox", &url);
    let bob = registered("bob-mailbox", &url);
    let bob_contact = add_as_contact(&alice, &bob, "Bob");
    add_as_contact(&bob, &alice, "Alice");

    let directory =
        std::env::temp_dir().join(format!("sharely-ffi-mailbox-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("report.pdf");
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 256) as u8).collect();
    std::fs::write(&source, &bytes).unwrap();

    let sent = alice
        .send_to_contact_via_mailbox(source.to_string_lossy().into_owned(), 65_536, bob_contact)
        .unwrap();
    assert_eq!(sent.chunk_count, 5);
    assert_eq!(sent.size_bytes, bytes.len() as u64 + 5 * 16);
    assert_eq!(sent.recipient_devices, 1);

    // Bob sees it, from the contact he saved.
    let inbox = bob.mailbox_inbox().unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].share_id, sent.share_id);
    assert_eq!(inbox[0].sender_name.as_deref(), Some("Alice"));
    assert_eq!(inbox[0].sender_device_id, alice.device_info().device_id);
    assert!(alice.mailbox_inbox().unwrap().is_empty());

    let received_directory = directory.join("bob-received");
    let summary = bob
        .receive_from_mailbox(
            sent.share_id.clone(),
            received_directory.to_string_lossy().into_owned(),
        )
        .unwrap();
    assert_eq!(summary.peer_contact_name.as_deref(), Some("Alice"));
    assert_eq!(summary.peer_fingerprint, alice.device_info().fingerprint);
    let hex: String = sent.share_id.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        std::fs::read(received_directory.join(format!("share-{hex}"))).unwrap(),
        bytes
    );

    // The only recipient has it, so the server deleted it.
    assert!(bob.mailbox_inbox().unwrap().is_empty());
    assert!(matches!(
        bob.receive_from_mailbox(
            sent.share_id,
            received_directory.to_string_lossy().into_owned()
        ),
        Err(SharelyError::Operation(_))
    ));
}

#[test]
fn a_share_from_a_stranger_is_listed_but_not_received() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let bob = registered("bob-stranger", &url);
    let mallory = registered("mallory-stranger", &url);
    let bob_contact = add_as_contact(&mallory, &bob, "Bob");

    let source =
        std::env::temp_dir().join(format!("sharely-ffi-stranger-{}.txt", std::process::id()));
    std::fs::write(&source, b"click this").unwrap();
    let sent = mallory
        .send_to_contact_via_mailbox(source.to_string_lossy().into_owned(), 1024, bob_contact)
        .unwrap();

    let inbox = bob.mailbox_inbox().unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].sender_name, None);
    let output =
        std::env::temp_dir().join(format!("sharely-ffi-stranger-out-{}", std::process::id()));
    let error = bob
        .receive_from_mailbox(sent.share_id, output.to_string_lossy().into_owned())
        .unwrap_err();
    assert!(error.to_string().contains("neither"), "{error}");

    // Sending needs recipients: an account with one device has no others.
    assert!(matches!(
        bob.send_to_own_devices_via_mailbox(source.to_string_lossy().into_owned(), 1024),
        Err(SharelyError::Operation(_))
    ));
}

#[test]
fn chunks_up_to_the_server_maximum_get_through() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice = registered("alice-large", &url);
    let bob = registered("bob-large", &url);
    let bob_contact = add_as_contact(&alice, &bob, "Bob");
    add_as_contact(&bob, &alice, "Alice");

    let directory = std::env::temp_dir().join(format!("sharely-ffi-large-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("video.bin");
    let chunk_size = 16 * 1024 * 1024 - 64;
    let bytes: Vec<u8> = (0..chunk_size as usize + 1000)
        .map(|i| (i % 253) as u8)
        .collect();
    std::fs::write(&source, &bytes).unwrap();
    let sent = alice
        .send_to_contact_via_mailbox(
            source.to_string_lossy().into_owned(),
            chunk_size,
            bob_contact,
        )
        .unwrap();
    assert_eq!(sent.chunk_count, 2);
    let output = directory.join("received");
    bob.receive_from_mailbox(sent.share_id.clone(), output.to_string_lossy().into_owned())
        .unwrap();
    let hex: String = sent.share_id.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        std::fs::read(output.join(format!("share-{hex}"))).unwrap(),
        bytes
    );
    // 32 MiB of test files; do not leave them in the temp directory.
    let _ = std::fs::remove_dir_all(&directory);
}
