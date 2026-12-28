//! The facade's server methods against the real server and a real PostgreSQL.
//!
//! Set TEST_DATABASE_URL to run; without it the test prints a note and passes.

use sharely_ffi::{
    AccountStatus, SharelyClient, SharelyError, TransferListener, TransferProgress, TransferWatch,
};
use sharely_server::payments::stripe::StripeConfig;
use sharely_server::payments::{PaymentConfig, Payments};
use sharely_server::{AppState, migrate, router};
use sqlx::postgres::PgPoolOptions;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};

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
    start_server_with(|_| PaymentConfig::default())
}

/// As `start_server`, with the payment providers `payments` makes; it is given
/// the address of a mock Stripe running on the same runtime.
fn start_server_with(
    payments: impl FnOnce(&str) -> PaymentConfig,
) -> Option<(tokio::runtime::Runtime, String)> {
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
        let stripe = axum::Router::new().route(
            "/v1/checkout/sessions",
            axum::routing::post(|| async {
                (
                    [("content-type", "application/json")],
                    r#"{"id":"cs_test_ffi","url":"https://checkout.stripe.com/c/pay/cs_test_ffi"}"#,
                )
            }),
        );
        let stripe_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stripe_url = format!("http://{}", stripe_listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(stripe_listener, stripe).await.unwrap() });
        let payments = Payments::new(payments(&stripe_url)).expect("payment providers");
        payments.register_products(&pool).await.unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = router(AppState::new(pool).with_payments(payments).with_blob_store(
            sharely_server::blobs::BlobStore::from_env().expect("SHARELY_S3_* configuration"),
        ));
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
        .send_to_contact_via_mailbox(
            source.to_string_lossy().into_owned(),
            65_536,
            bob_contact.clone(),
        )
        .unwrap();
    assert_eq!(sent.chunk_count, 5);
    assert_eq!(sent.size_bytes, bytes.len() as u64 + 5 * 16);
    assert_eq!(sent.recipient_devices, 1);

    // Bob sees it, from the contact he saved.
    let inbox = bob.mailbox_inbox().unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].share_id, sent.share_id);
    assert_eq!(inbox[0].sender_name.as_deref(), Some("Alice"));
    assert_eq!(inbox[0].file_name.as_deref(), Some("report.pdf"));
    assert_eq!(inbox[0].sender_device_id, alice.device_info().device_id);
    assert!(alice.mailbox_inbox().unwrap().is_empty());

    let received_directory = directory.join("bob-received");
    let summary = bob
        .receive_from_mailbox(
            sent.share_id.clone(),
            received_directory.to_string_lossy().into_owned(),
            None,
        )
        .unwrap();
    assert_eq!(summary.peer_contact_name.as_deref(), Some("Alice"));
    assert_eq!(summary.peer_fingerprint, alice.device_info().fingerprint);
    // It is saved under Alice's file name, with a type for opening it.
    assert_eq!(summary.file_name, "report.pdf");
    assert_eq!(summary.media_type, "application/pdf");
    let saved = received_directory.join("report.pdf");
    assert_eq!(summary.path, saved.to_string_lossy());
    assert_eq!(std::fs::read(&saved).unwrap(), bytes);
    let hex: String = sent.share_id.iter().map(|b| format!("{b:02x}")).collect();
    assert!(!received_directory.join(format!("share-{hex}")).exists());

    // The same name again does not overwrite the first.
    let again = alice
        .send_to_contact_via_mailbox(
            source.to_string_lossy().into_owned(),
            65_536,
            bob_contact.clone(),
        )
        .unwrap();
    let second = bob
        .receive_from_mailbox(
            again.share_id,
            received_directory.to_string_lossy().into_owned(),
            None,
        )
        .unwrap();
    assert_eq!(
        second.path,
        received_directory.join("report (1).pdf").to_string_lossy()
    );
    assert_eq!(std::fs::read(&saved).unwrap(), bytes);

    // The only recipient has it, so the server deleted it.
    assert!(bob.mailbox_inbox().unwrap().is_empty());

    // What Bob does not want goes without being fetched, and only once.
    let unwanted = alice
        .send_to_contact_via_mailbox(
            source.to_string_lossy().into_owned(),
            65_536,
            bob_contact.clone(),
        )
        .unwrap();
    assert!(
        alice
            .dismiss_mailbox_share(unwanted.share_id.clone())
            .is_err()
    );
    bob.dismiss_mailbox_share(unwanted.share_id.clone())
        .unwrap();
    assert!(bob.mailbox_inbox().unwrap().is_empty());
    assert!(bob.dismiss_mailbox_share(unwanted.share_id).is_err());
    assert!(matches!(
        bob.receive_from_mailbox(
            sent.share_id,
            received_directory.to_string_lossy().into_owned(),
            None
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
        .receive_from_mailbox(sent.share_id, output.to_string_lossy().into_owned(), None)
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
    let summary = bob
        .receive_from_mailbox(
            sent.share_id.clone(),
            output.to_string_lossy().into_owned(),
            None,
        )
        .unwrap();
    assert_eq!(summary.path, output.join("video.bin").to_string_lossy());
    assert_eq!(summary.media_type, "application/octet-stream");
    assert_eq!(std::fs::read(&summary.path).unwrap(), bytes);
    // 32 MiB of test files; do not leave them in the temp directory.
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_share_link_opens_once_for_anyone_with_it() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice = registered("alice-link", &url);
    let directory = std::env::temp_dir().join(format!("sharely-ffi-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let work = directory.join("cache").to_string_lossy().into_owned();
    let source = directory.join("photo of us.jpg");
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i * 13 % 256) as u8).collect();
    std::fs::write(&source, &bytes).unwrap();

    let link = alice
        .create_share_link(
            source.to_string_lossy().into_owned(),
            65_536,
            Some(2),
            Some(1),
            work.clone(),
        )
        .unwrap();
    let link_url = link.url.clone().unwrap();
    assert!(link_url.starts_with(&format!("{url}/l/")), "{link_url}");
    assert!(
        !link_url.split('#').next().unwrap().contains("photo"),
        "name stays in the fragment"
    );
    assert_eq!(link.chunk_count, 4);
    assert_eq!(link.max_downloads, Some(1));
    assert!(
        !std::path::Path::new(&work)
            .read_dir()
            .unwrap()
            .any(|_| true),
        "staging is cleaned"
    );

    // Listed with its name and address on this device, and only there.
    let listed = alice.list_share_links().unwrap();
    assert_eq!(listed[0].url, link.url);
    assert_eq!(listed[0].name.as_deref(), Some("photo of us.jpg"));

    // Someone with no account and no server set opens it.
    let stranger = SharelyClient::new(database("link-stranger")).unwrap();
    let downloads = directory.join("downloads");
    let opened = stranger
        .open_share_link(link_url.clone(), downloads.to_string_lossy().into_owned())
        .unwrap();
    assert_eq!(opened.file_name, "photo of us.jpg");
    assert_eq!(opened.size_bytes, bytes.len() as u64);
    assert_eq!(
        opened.path,
        downloads.join("photo of us.jpg").to_string_lossy()
    );
    assert_eq!(std::fs::read(&opened.path).unwrap(), bytes);

    // The one allowed download is used up.
    assert!(
        stranger
            .open_share_link(link_url.clone(), downloads.to_string_lossy().into_owned())
            .is_err()
    );
    let listed = alice.list_share_links().unwrap();
    let mine = listed.iter().find(|l| l.link_id == link.link_id).unwrap();
    assert_eq!(mine.download_count, 1);
    assert_eq!(mine.url, link.url);
    // Whoever reads the database does not get the link.
    let key = link_url.split("k=").nth(1).unwrap().split('&').next();
    let folder = std::env::temp_dir().join(format!(
        "sharely-ffi-server-{}-alice-link",
        std::process::id()
    ));
    for file in std::fs::read_dir(folder).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        let key = key.unwrap().as_bytes();
        assert!(!bytes.windows(key.len()).any(|part| part == key));
    }

    // A link with an altered key fails without leaving a partial file behind.
    let second = alice
        .create_share_link(
            source.to_string_lossy().into_owned(),
            65_536,
            None,
            None,
            work.clone(),
        )
        .unwrap();
    let good = second.url.unwrap();
    let (before, fragment) = good.split_once("#k=").unwrap();
    let flipped = if fragment.starts_with('A') { 'B' } else { 'A' };
    let bad = format!("{before}#k={flipped}{}", &fragment[1..]);
    let tampered_dir = directory.join("tampered");
    assert!(
        stranger
            .open_share_link(bad, tampered_dir.to_string_lossy().into_owned())
            .is_err()
    );
    assert_eq!(std::fs::read_dir(&tampered_dir).unwrap().count(), 0);
    // A second open of the good link does not overwrite the first file.
    let again = stranger
        .open_share_link(good, downloads.to_string_lossy().into_owned())
        .unwrap();
    assert_eq!(
        again.path,
        downloads.join("photo of us (1).jpg").to_string_lossy()
    );

    // The free plan allows three live links.
    alice
        .create_share_link(
            source.to_string_lossy().into_owned(),
            65_536,
            None,
            None,
            work.clone(),
        )
        .unwrap();
    let error = alice
        .create_share_link(
            source.to_string_lossy().into_owned(),
            65_536,
            None,
            None,
            work.clone(),
        )
        .unwrap_err();
    assert!(
        matches!(&error, SharelyError::LimitReached(message) if message.contains("share links")),
        "{error}"
    );

    // Deleting one frees a slot, and its link stops working.
    alice.delete_share_link(link.link_id.clone()).unwrap();
    assert!(
        alice
            .list_share_links()
            .unwrap()
            .iter()
            .all(|l| l.link_id != link.link_id)
    );
    alice
        .create_share_link(
            source.to_string_lossy().into_owned(),
            65_536,
            None,
            None,
            work,
        )
        .unwrap();

    // Links on plain-http servers other than localhost are refused.
    let insecure = link_url.replace(&url, "http://example.org");
    assert!(
        stranger
            .open_share_link(insecure, downloads.to_string_lossy().into_owned())
            .is_err()
    );
    let _ = std::fs::remove_dir_all(&directory);
}

/// `joiner` asks to join `approver`'s account and is approved.
#[test]
fn a_share_started_nearby_is_handed_to_the_mailbox_under_its_id() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice = registered("alice-handover", &url);
    let bob = registered("bob-handover", &url);
    add_as_contact(&alice, &bob, "Bob");
    add_as_contact(&bob, &alice, "Alice");
    let bob_device = bob.device_info().device_id;

    let directory =
        std::env::temp_dir().join(format!("sharely-ffi-handover-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("holiday.mov");
    let file = source.to_string_lossy().into_owned();
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i * 13 % 256) as u8).collect();
    std::fs::write(&source, &bytes).unwrap();

    // The share a LAN send would use (send_file_to_contact with this id).
    let share_id = vec![0x5a; 16];
    let prepared = alice
        .create_file_share(file.clone(), 65_536, share_id.clone())
        .unwrap();
    assert_eq!(prepared.chunk_count, 5);

    let refused = |share_id: Vec<u8>, device_id: Vec<u8>| {
        alice
            .send_share_via_mailbox(share_id, file.clone(), device_id)
            .unwrap_err()
            .to_string()
    };
    assert!(refused(vec![1; 16], bob_device.clone()).contains("no share with that id"));
    assert!(refused(share_id.clone(), alice.device_info().device_id).contains("itself"));
    assert!(refused(share_id.clone(), vec![7; 16]).contains("neither"));

    // Handed to the mailbox, it keeps its id, so Bob's download into the folder
    // he was receiving into keeps whatever the LAN already brought.
    let sent = alice
        .send_share_via_mailbox(share_id.clone(), file.clone(), bob_device)
        .unwrap();
    assert_eq!(sent.share_id, share_id);
    assert_eq!(sent.chunk_count, 5);
    assert_eq!(sent.recipient_devices, 1);
    let inbox = bob.mailbox_inbox().unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].share_id, share_id);
    let received_directory = directory.join("bob");
    let summary = bob
        .receive_from_mailbox(
            share_id.clone(),
            received_directory.to_string_lossy().into_owned(),
            None,
        )
        .unwrap();
    assert_eq!(summary.peer_contact_name.as_deref(), Some("Alice"));
    assert_eq!(std::fs::read(&summary.path).unwrap(), bytes);
    assert_eq!(
        summary.path,
        received_directory.join("holiday.mov").to_string_lossy()
    );
    assert_eq!(summary.media_type, "video/quicktime");

    // A file that changed since its share was made is not handed over: the
    // receiver's chunks would be of the old content.
    let other = vec![0x5b; 16];
    alice
        .create_file_share(file.clone(), 65_536, other.clone())
        .unwrap();
    std::fs::write(&source, b"edited").unwrap();
    assert!(refused(other, bob.device_info().device_id).contains("changed"));
    drop((alice, bob));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn usage_counts_what_the_server_keeps_and_explains_a_full_allowance() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice = registered("alice-usage", &url);
    let bob = registered("bob-usage", &url);
    let bob_contact = add_as_contact(&alice, &bob, "Bob");
    add_as_contact(&bob, &alice, "Alice");

    let fresh = alice.fetch_usage().unwrap();
    assert_eq!(fresh.plan_id, "free");
    assert_eq!(
        (
            fresh.mailbox_used_bytes,
            fresh.mailbox_shares,
            fresh.active_share_links
        ),
        (0, 0, 0)
    );
    assert_eq!(fresh.mailbox_quota_bytes, 5 * 1024 * 1024 * 1024);
    assert_eq!(fresh.active_share_links_limit, Some(3));
    assert_eq!(fresh.lines[0].detail, "0 bytes of 5 GB used");
    assert!(fresh.lines.iter().all(|line| !line.limit_reached));

    let directory = std::env::temp_dir().join(format!("sharely-ffi-usage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("plan.pdf");
    let file = source.to_string_lossy().into_owned();
    std::fs::write(&source, vec![7u8; 200_000]).unwrap();
    let work = directory.join("work").to_string_lossy().into_owned();

    // A mailbox share counts until it is downloaded.
    let sent = alice
        .send_to_contact_via_mailbox(file.clone(), 65_536, bob_contact)
        .unwrap();
    let usage = alice.fetch_usage().unwrap();
    assert_eq!(usage.mailbox_used_bytes, sent.size_bytes);
    assert_eq!(usage.mailbox_shares, 1);
    assert_eq!(usage.lines[0].detail, "195.4 KB of 5 GB used");
    bob.receive_from_mailbox(
        sent.share_id,
        directory.join("bob").to_string_lossy().into_owned(),
        None,
    )
    .unwrap();
    assert_eq!(alice.fetch_usage().unwrap().mailbox_used_bytes, 0);

    // The free plan's three links, then a fourth is refused with an explanation.
    for _ in 0..3 {
        alice
            .create_share_link(file.clone(), 65_536, None, None, work.clone())
            .unwrap();
    }
    let usage = alice.fetch_usage().unwrap();
    let links = &usage.lines[1];
    assert_eq!(links.detail, "3 of 3 active");
    assert!(links.limit_reached);
    assert!(links.explanation.contains("Delete one"));
    match alice.create_share_link(file.clone(), 65_536, None, None, work.clone()) {
        Err(SharelyError::LimitReached(message)) => {
            assert!(message.contains("share links"), "{message}");
            assert!(message.ends_with("See Usage under Account."), "{message}");
        }
        other => panic!("expected LimitReached, got {other:?}"),
    }
    // Deleting a link makes room again.
    let first = alice.list_share_links().unwrap().remove(0);
    alice.delete_share_link(first.link_id).unwrap();
    assert_eq!(alice.fetch_usage().unwrap().active_share_links, 2);

    // Bob's usage is his own.
    assert_eq!(bob.fetch_usage().unwrap().active_share_links, 0);
    drop((alice, bob));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn transfers_are_kept_in_each_devices_history() {
    use sharely_ffi::{TransferDirection, TransferRoute};
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice = registered("alice-history", &url);
    let bob = registered("bob-history", &url);
    let bob_contact = add_as_contact(&alice, &bob, "Bob");
    add_as_contact(&bob, &alice, "Alice");
    assert!(alice.transfer_history(10).unwrap().is_empty());

    let directory =
        std::env::temp_dir().join(format!("sharely-ffi-history-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("minutes.txt");
    std::fs::write(&source, b"we agreed on everything").unwrap();
    let file = source.to_string_lossy().into_owned();

    let sent = alice
        .send_to_contact_via_mailbox(file.clone(), 65_536, bob_contact)
        .unwrap();
    let received = bob
        .receive_from_mailbox(
            sent.share_id.clone(),
            directory.join("bob").to_string_lossy().into_owned(),
            None,
        )
        .unwrap();

    let history = alice.transfer_history(10).unwrap();
    assert_eq!(history.len(), 1);
    let entry = &history[0];
    assert_eq!(
        (entry.direction, entry.route, entry.succeeded),
        (TransferDirection::Sent, TransferRoute::Mailbox, true)
    );
    assert_eq!(entry.file_name, "minutes.txt");
    assert_eq!(entry.size_bytes, 23);
    assert_eq!(entry.peer_name.as_deref(), Some("Bob"));
    assert_eq!(entry.share_id, sent.share_id);
    assert_eq!(entry.path, None, "a sent copy is not kept");

    let history = bob.transfer_history(10).unwrap();
    let entry = &history[0];
    assert_eq!(
        (entry.direction, entry.route, entry.succeeded),
        (TransferDirection::Received, TransferRoute::Mailbox, true)
    );
    assert_eq!(entry.file_name, "minutes.txt");
    assert_eq!(entry.size_bytes, 23);
    assert_eq!(entry.peer_name.as_deref(), Some("Alice"));
    assert_eq!(entry.peer_device_id, alice.device_info().device_id);
    assert_eq!(entry.path.as_deref(), Some(received.path.as_str()));
    assert!(entry.at_unix > 1_700_000_000);

    // A failure is kept too, with why.
    assert!(
        bob.receive_from_mailbox(vec![9; 16], directory.to_string_lossy().into_owned(), None)
            .is_err()
    );
    let failed = &bob.transfer_history(10).unwrap()[0];
    assert!(!failed.succeeded);
    assert_eq!(failed.share_id, vec![9; 16]);
    assert!(
        failed
            .error
            .as_deref()
            .is_some_and(|error| !error.is_empty())
    );

    // Links: made by Alice, opened by Bob.
    let work = directory.join("work").to_string_lossy().into_owned();
    let link = alice
        .create_share_link(file, 65_536, None, None, work)
        .unwrap();
    let opened = bob
        .open_share_link(
            link.url.unwrap(),
            directory.join("opened").to_string_lossy().into_owned(),
        )
        .unwrap();
    let made = &alice.transfer_history(10).unwrap()[0];
    assert_eq!(
        (made.direction, made.route, made.share_id.clone()),
        (TransferDirection::Sent, TransferRoute::Link, link.link_id)
    );
    let fetched = &bob.transfer_history(10).unwrap()[0];
    assert_eq!(
        (fetched.direction, fetched.route),
        (TransferDirection::Received, TransferRoute::Link)
    );
    assert_eq!(fetched.path.as_deref(), Some(opened.path.as_str()));

    // Forgetting entries leaves the files alone.
    assert_eq!(bob.transfer_history(10).unwrap().len(), 3);
    assert!(bob.delete_transfer(fetched.id).unwrap());
    assert_eq!(bob.transfer_history(10).unwrap().len(), 2);
    bob.clear_transfer_history().unwrap();
    assert!(bob.transfer_history(10).unwrap().is_empty());
    assert!(std::path::Path::new(&received.path).is_file());
    assert_eq!(alice.transfer_history(10).unwrap().len(), 2);
    drop((alice, bob));
    let _ = std::fs::remove_dir_all(directory);
}

fn pair(approver: &SharelyClient, joiner: &SharelyClient) {
    let user_id = approver.own_account().unwrap().unwrap().user_id;
    let request = joiner.join_request(user_id.clone()).unwrap();
    // Not approved yet.
    assert!(joiner.join_account(user_id.clone()).is_err());
    let shown = approver.describe_join_request(request.clone()).unwrap();
    assert_eq!(shown.fingerprint, joiner.device_info().fingerprint);
    assert_eq!(shown.user_id, user_id);
    approver.approve_device(request.clone()).unwrap();
    // The same request cannot add the device twice.
    assert!(approver.approve_device(request).is_err());
    let joined = joiner.join_account(user_id.clone()).unwrap();
    assert_eq!(joined.user_id, user_id);
}

#[test]
fn paired_devices_sync_clipboard_and_notes() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("sync-phone", &url);
    let laptop = SharelyClient::new(database("sync-laptop")).unwrap();
    laptop.connect_server(url.clone()).unwrap();

    // A request for one account cannot be approved by another.
    let stranger = registered("sync-stranger", &url);
    let user_id = phone.own_account().unwrap().unwrap().user_id;
    let request = laptop.join_request(user_id).unwrap();
    assert!(stranger.approve_device(request).is_err());
    assert!(
        stranger
            .approve_device("sharely-join:garbage".into())
            .is_err()
    );

    pair(&phone, &laptop);
    assert_eq!(phone.own_account().unwrap().unwrap().devices.len(), 2);

    // Clipboard: off by default, so nothing is sent or applied.
    assert!(
        phone
            .send_clipboard("text/plain".into(), b"x".to_vec())
            .is_err()
    );
    assert_eq!(laptop.receive_clipboard(0).unwrap().map(|c| c.data), None);
    phone.set_clipboard_sync(true).unwrap();
    laptop.set_clipboard_sync(true).unwrap();
    phone
        .send_clipboard("text/plain".into(), b"first".to_vec())
        .unwrap();
    phone
        .send_clipboard("text/plain".into(), b"second".to_vec())
        .unwrap();
    let clip = laptop.receive_clipboard(0).unwrap().expect("a clip");
    assert_eq!(clip.data, b"second", "only the newest item is delivered");
    assert_eq!(clip.mime, "text/plain");
    assert_eq!(laptop.receive_clipboard(0).unwrap().map(|c| c.data), None);
    // The sender does not get its own item back.
    assert_eq!(phone.receive_clipboard(0).unwrap().map(|c| c.data), None);

    // A long poll returns as soon as an item arrives.
    let started = std::time::Instant::now();
    std::thread::scope(|scope| {
        let waiter = scope.spawn(|| laptop.receive_clipboard(15).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(500));
        phone
            .send_clipboard("text/plain".into(), b"third".to_vec())
            .unwrap();
        assert_eq!(waiter.join().unwrap().unwrap().data, b"third");
    });
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    laptop.clear_server_clipboard().unwrap();

    // Notes: created on the phone, edited on both, merged.
    let note = phone.create_note("Groceries".into()).unwrap();
    phone.set_note_text(note.clone(), "milk\n".into()).unwrap();
    let report = phone.sync_documents(0).unwrap();
    assert_eq!(report.posted, 2);
    let report = laptop.sync_documents(0).unwrap();
    assert!(report.applied >= 2, "{report:?}");
    assert!(report.skipped.is_empty(), "{report:?}");
    assert_eq!(report.changed_doc_ids, vec![note.clone()]);
    assert_eq!(laptop.note_text(note.clone()).unwrap(), "milk\n");
    let titles: Vec<String> = laptop
        .list_documents()
        .unwrap()
        .into_iter()
        .map(|d| d.title)
        .collect();
    assert_eq!(titles, vec!["Groceries".to_string()]);

    // Concurrent edits on both devices merge.
    laptop
        .splice_note(note.clone(), 5, 0, "eggs\n".into())
        .unwrap();
    phone
        .splice_note(note.clone(), 0, 0, "bread\n".into())
        .unwrap();
    laptop.sync_documents(0).unwrap();
    phone.sync_documents(0).unwrap();
    laptop.sync_documents(0).unwrap();
    let merged = phone.note_text(note.clone()).unwrap();
    assert_eq!(merged, laptop.note_text(note.clone()).unwrap());
    assert_eq!(merged, "bread\nmilk\neggs\n");
    // Nothing left: a sync with nothing to do returns empty.
    let idle = phone.sync_documents(0).unwrap();
    assert_eq!((idle.posted, idle.applied), (0, 0));

    // A third device added by the laptop: the phone learns of it from its ops,
    // refreshing its chain on the way, and the tablet reads the existing note
    // from the snapshot the laptop sent when adding it.
    let tablet = SharelyClient::new(database("sync-tablet")).unwrap();
    tablet.connect_server(url.clone()).unwrap();
    pair(&laptop, &tablet);
    laptop.sync_documents(0).unwrap();
    tablet.sync_documents(0).unwrap();
    assert_eq!(
        tablet.note_text(note.clone()).unwrap(),
        "bread\nmilk\neggs\n"
    );
    tablet.set_note_text(note.clone(), "done".into()).unwrap();
    tablet.sync_documents(0).unwrap();
    assert_eq!(phone.own_account().unwrap().unwrap().devices.len(), 2);
    let report = phone.sync_documents(0).unwrap();
    assert!(report.skipped.is_empty(), "{report:?}");
    assert_eq!(phone.note_text(note.clone()).unwrap(), "done");
    assert_eq!(phone.own_account().unwrap().unwrap().devices.len(), 3);

    // Deleting a note removes it everywhere.
    phone.delete_document(note).unwrap();
    phone.sync_documents(0).unwrap();
    laptop.sync_documents(0).unwrap();
    assert!(laptop.list_documents().unwrap().is_empty());
}

#[test]
fn a_revoked_device_is_cut_off_and_sync_continues_without_it() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("revoke-phone", &url);
    let mut others = Vec::new();
    for name in ["revoke-laptop", "revoke-tablet", "revoke-watch"] {
        let device = SharelyClient::new(database(name)).unwrap();
        device.connect_server(url.clone()).unwrap();
        pair(&phone, &device);
        others.push(device);
    }
    let [laptop, tablet, watch] = <[_; 3]>::try_from(others).ok().unwrap();
    for device in [&phone, &laptop, &tablet, &watch] {
        device.refresh_account().unwrap();
        device.set_clipboard_sync(true).unwrap();
    }
    let note = phone.create_note("Plans".into()).unwrap();
    phone.sync_documents(0).unwrap();
    for device in [&laptop, &tablet, &watch] {
        device.sync_documents(0).unwrap();
    }

    // The laptop edits while it still believes the tablet is in the account.
    laptop
        .set_note_text(note.clone(), "secret plan".into())
        .unwrap();
    tablet
        .set_note_text(note.clone(), "from the tablet".into())
        .unwrap();

    // This device and unknown devices cannot be revoked.
    let tablet_id = tablet.device_info().device_id;
    assert!(phone.revoke_device(phone.device_info().device_id).is_err());
    assert!(phone.revoke_device(vec![7; 16]).is_err());
    let account = phone.revoke_device(tablet_id.clone()).unwrap();
    assert_eq!(account.devices.len(), 3);
    assert!(account.devices.iter().all(|d| d.device_id != tablet_id));
    assert!(
        phone.revoke_device(tablet_id.clone()).is_err(),
        "already revoked"
    );

    // The laptop's queued op was sealed to the tablet too and is refused; sync
    // refreshes the chain and sends a snapshot sealed to the devices left.
    let report = laptop.sync_documents(0).unwrap();
    assert!(report.posted >= 1, "{report:?}");
    assert_eq!(laptop.own_account().unwrap().unwrap().devices.len(), 3);
    phone.sync_documents(0).unwrap();
    assert_eq!(phone.note_text(note.clone()).unwrap(), "secret plan");

    // The watch sends a clipboard item sealed for the old device list: it is
    // re-sealed after a refresh and arrives.
    assert_eq!(watch.own_account().unwrap().unwrap().devices.len(), 4);
    watch
        .send_clipboard("text/plain".into(), b"after revoke".to_vec())
        .unwrap();
    assert_eq!(
        phone.receive_clipboard(0).unwrap().unwrap().data,
        b"after revoke"
    );

    // The tablet can no longer sign in, send or receive, and its edit never
    // reaches anyone.
    assert!(tablet.sign_in().is_err());
    assert!(tablet.sync_documents(0).is_err());
    assert!(tablet.receive_clipboard(0).is_err());
    // Asking for its status finds the phone's signed revocation: the tablet
    // leaves the account and says why until the user dismisses the notice.
    assert_eq!(tablet.account_status().unwrap(), AccountStatus::Removed);
    assert!(tablet.own_account().unwrap().is_none());
    assert!(tablet.refresh_account().is_err());
    assert_eq!(
        tablet.left_account_status().unwrap(),
        AccountStatus::Removed
    );
    tablet.dismiss_account_notice().unwrap();
    assert_eq!(tablet.account_status().unwrap(), AccountStatus::NoAccount);
    watch.sync_documents(0).unwrap();
    assert_eq!(watch.note_text(note.clone()).unwrap(), "secret plan");
}

#[test]
fn an_account_contact_and_a_group_reach_every_device() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice_phone = registered("alice-phone-group", &url);
    let alice_laptop = SharelyClient::new(database("alice-laptop-group")).unwrap();
    alice_laptop.connect_server(url.clone()).unwrap();
    pair(&alice_phone, &alice_laptop);
    let bob = registered("bob-group", &url);
    let carol = registered("carol-group", &url);
    let alice_id = alice_phone.own_account().unwrap().unwrap().user_id;
    let bob_id = bob.own_account().unwrap().unwrap().user_id;

    // Adding by account id brings in every device of the account.
    let alice_contact = bob
        .add_account_contact("Alice".into(), alice_id.clone(), true)
        .unwrap();
    assert_eq!(alice_contact.user_id.as_deref(), Some(alice_id.as_slice()));
    assert_eq!(alice_contact.devices.len(), 2);
    assert_eq!(alice_contact.verification, "fingerprint");
    assert!(
        bob.add_account_contact("Me".into(), bob_id.clone(), true)
            .is_err()
    );
    assert!(
        bob.add_account_contact("Again".into(), alice_id.clone(), true)
            .is_err()
    );
    // A device contact cannot be refreshed from the server.
    let carol_contact = add_as_contact(&bob, &carol, "Carol");
    assert!(bob.refresh_contact(carol_contact.clone()).is_err());
    for device in [&alice_phone, &alice_laptop] {
        device
            .add_account_contact("Bob".into(), bob_id.clone(), true)
            .unwrap();
    }
    add_as_contact(&carol, &bob, "Bob");

    // A group of Alice's devices and Carol.
    let mut device_ids: Vec<Vec<u8>> = alice_contact
        .devices
        .iter()
        .map(|device| device.device_id.clone())
        .collect();
    device_ids.push(carol.device_info().device_id);
    let group = bob
        .create_recipient_group("Project".into(), device_ids)
        .unwrap();

    let directory = std::env::temp_dir().join(format!("sharely-ffi-group-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("plan.txt");
    std::fs::write(&source, b"the plan").unwrap();
    let sent = bob
        .send_to_group_via_mailbox(
            source.to_string_lossy().into_owned(),
            65_536,
            group.group_id.clone(),
        )
        .unwrap();
    assert_eq!(sent.recipient_devices, 3);
    for (name, device) in [
        ("phone", &alice_phone),
        ("laptop", &alice_laptop),
        ("carol", &carol),
    ] {
        let inbox = device.mailbox_inbox().unwrap();
        assert_eq!(inbox.len(), 1, "{name}");
        assert_eq!(inbox[0].sender_name.as_deref(), Some("Bob"));
        let output = directory.join(name);
        device
            .receive_from_mailbox(
                sent.share_id.clone(),
                output.to_string_lossy().into_owned(),
                None,
            )
            .unwrap();
    }

    // Alice adds a tablet; Bob picks it up by refreshing the contact.
    let alice_tablet = SharelyClient::new(database("alice-tablet-group")).unwrap();
    alice_tablet.connect_server(url.clone()).unwrap();
    pair(&alice_phone, &alice_tablet);
    let refreshed = bob
        .refresh_contact(alice_contact.contact_id.clone())
        .unwrap();
    assert_eq!(refreshed.devices.len(), 3);

    // The group follows Alice's devices: it reaches the tablet with no change to
    // the group. Removing Carol leaves her out of its next share.
    assert!(bob.remove_contact(carol_contact).unwrap());
    let listed = bob.list_recipient_groups().unwrap();
    assert_eq!(
        listed[0].contact_ids,
        vec![alice_contact.contact_id.clone()]
    );
    assert_eq!(listed[0].device_ids.len(), 3);
    let again = bob
        .send_to_group_via_mailbox(
            source.to_string_lossy().into_owned(),
            65_536,
            group.group_id,
        )
        .unwrap();
    assert_eq!(again.recipient_devices, 3);
    let inbox = alice_tablet.mailbox_inbox().unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].share_id, again.share_id);
    assert!(carol.mailbox_inbox().unwrap().is_empty());
}

#[test]
fn a_file_from_a_device_added_meanwhile_names_its_sender() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("met-phone", &url);
    let laptop = SharelyClient::new(database("met-laptop")).unwrap();
    laptop.connect_server(url.clone()).unwrap();
    pair(&phone, &laptop);
    phone.refresh_account().unwrap();

    // The laptop adds a tablet, which sends a file before the phone hears of it.
    let tablet = SharelyClient::new(database("met-tablet")).unwrap();
    tablet.connect_server(url).unwrap();
    pair(&laptop, &tablet);
    let directory = std::env::temp_dir().join(format!("sharely-ffi-met-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("plan.txt");
    std::fs::write(&source, b"the plan").unwrap();
    tablet
        .send_to_own_devices_via_mailbox(source.to_string_lossy().into_owned(), 65_536)
        .unwrap();
    assert_eq!(phone.own_account().unwrap().unwrap().devices.len(), 2);

    let inbox = phone.mailbox_inbox().unwrap();
    assert_eq!(inbox.len(), 1);
    assert!(inbox[0].sender_name.is_some());
    assert_eq!(inbox[0].file_name.as_deref(), Some("plan.txt"));
    assert_eq!(phone.own_account().unwrap().unwrap().devices.len(), 3);
}

#[test]
fn a_deleted_account_is_gone_from_the_server_and_this_device() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("delete-phone", &url);
    let laptop = SharelyClient::new(database("delete-laptop")).unwrap();
    laptop.connect_server(url.clone()).unwrap();
    pair(&phone, &laptop);
    let user_id = phone.own_account().unwrap().unwrap().user_id;
    let note = phone.create_note("Keep".into()).unwrap();
    phone.set_note_text(note.clone(), "mine".into()).unwrap();
    phone.sync_documents(0).unwrap();
    laptop.sync_documents(0).unwrap();

    phone.delete_account().unwrap();

    // This device has no account any more, but keeps its own copy of the note.
    assert!(phone.own_account().unwrap().is_none());
    assert_eq!(phone.note_text(note.clone()).unwrap(), "mine");
    assert!(phone.delete_account().is_err());
    // The device that deleted the account needs no notice.
    assert_eq!(phone.account_status().unwrap(), AccountStatus::NoAccount);
    // The other device is cut off: it cannot sign in. Asking for its status
    // finds the account gone, so it leaves the account and keeps its note.
    assert!(laptop.sign_in().is_err());
    assert_eq!(laptop.account_status().unwrap(), AccountStatus::Deleted);
    assert!(laptop.own_account().unwrap().is_none());
    assert_eq!(
        laptop.left_account_status().unwrap(),
        AccountStatus::Deleted
    );
    assert_eq!(laptop.note_text(note.clone()).unwrap(), "mine");
    assert!(laptop.refresh_account().is_err());
    assert!(laptop.sync_documents(0).is_err());
    // An account this server never held is not taken for a deleted one: created
    // while the server was out of reach, it stays and is uploaded later.
    let offline = SharelyClient::new(database("delete-offline")).unwrap();
    offline.connect_server("http://127.0.0.1:9".into()).unwrap();
    assert!(offline.create_account().is_err());
    offline.connect_server(url.clone()).unwrap();
    assert!(offline.account_status().is_err());
    assert!(offline.own_account().unwrap().is_some());
    offline.create_account().unwrap();
    assert_eq!(offline.account_status().unwrap(), AccountStatus::Active);
    // The account id is free on the server: joining it is refused.
    let tablet = SharelyClient::new(database("delete-tablet")).unwrap();
    tablet.connect_server(url).unwrap();
    assert!(tablet.join_account(user_id).is_err());
    // The phone can start a new account, and its note goes with it.
    let fresh = phone.create_account().unwrap();
    assert_eq!(fresh.devices.len(), 1);
    assert_eq!(phone.account_status().unwrap(), AccountStatus::Active);
    phone.sync_documents(0).unwrap();
    assert_eq!(phone.note_text(note).unwrap(), "mine");
}

#[test]
fn a_folder_file_reaches_the_other_devices_and_can_be_resent() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("phone-folder", &url);
    let laptop = SharelyClient::new(database("laptop-folder")).unwrap();
    laptop.connect_server(url.clone()).unwrap();
    pair(&phone, &laptop);

    let directory = std::env::temp_dir().join(format!("sharely-ffi-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let bodies = |name: &str| directory.join(name).to_string_lossy().into_owned();
    let source = directory.join("holiday.jpg");
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i * 13 % 256) as u8).collect();
    std::fs::write(&source, &bytes).unwrap();

    let folder = phone.create_folder("Photos".into()).unwrap();
    assert!(
        phone
            .add_folder_file(
                folder.clone(),
                source.to_string_lossy().into_owned(),
                "../escape".into(),
                bodies("phone"),
                65_536,
            )
            .is_err()
    );
    let added = phone
        .add_folder_file(
            folder.clone(),
            source.to_string_lossy().into_owned(),
            "2026/holiday.jpg".into(),
            bodies("phone"),
            65_536,
        )
        .unwrap();
    assert_eq!(added.size, bytes.len() as u64);
    // The body is kept on the server, not sent through the mailbox.
    assert!(added.kept_on_server);
    assert_eq!(added.share_id, None);
    let storage = phone.kept_storage().unwrap();
    assert_eq!(storage.files, 1);
    assert!(storage.used_bytes > bytes.len() as u64);
    assert_eq!(storage.quota_bytes, 1024 * 1024 * 1024);
    phone.sync_documents(0).unwrap();

    // The laptop gets the entry by document sync and the body from the server.
    laptop.sync_documents(0).unwrap();
    assert_eq!(
        laptop.folder_files(folder.clone()).unwrap(),
        vec![added.clone()]
    );
    assert!(laptop.mailbox_inbox().unwrap().is_empty());
    let fetched = laptop
        .fetch_folder_file(folder.clone(), "2026/holiday.jpg".into(), bodies("laptop"))
        .unwrap();
    assert_eq!(std::fs::read(&fetched).unwrap(), bytes);
    // Once fetched it is served from the local copy.
    assert_eq!(
        laptop
            .fetch_folder_file(folder.clone(), "2026/holiday.jpg".into(), bodies("laptop"))
            .unwrap(),
        fetched
    );
    // The phone has its own copy without downloading.
    assert_eq!(
        std::fs::read(
            phone
                .fetch_folder_file(folder.clone(), "2026/holiday.jpg".into(), bodies("phone"))
                .unwrap()
        )
        .unwrap(),
        bytes
    );
    // Replacing the entry with the same content keeps the kept body.
    let mut same = added.clone();
    same.modified += 1;
    same.kept_on_server = false;
    laptop.put_folder_files(folder.clone(), vec![same]).unwrap();
    assert!(laptop.folder_files(folder.clone()).unwrap()[0].kept_on_server);
    assert_eq!(laptop.kept_storage().unwrap().files, 1);

    // A tablet that joins later fetches it from the server too.
    let tablet = SharelyClient::new(database("tablet-folder")).unwrap();
    tablet.connect_server(url.clone()).unwrap();
    pair(&phone, &tablet);
    laptop.refresh_account().unwrap();
    laptop.sync_documents(0).unwrap();
    phone.sync_documents(0).unwrap();
    tablet.sync_documents(0).unwrap();
    assert_eq!(tablet.folder_files(folder.clone()).unwrap().len(), 1);
    let fetched = tablet
        .fetch_folder_file(folder.clone(), "2026/holiday.jpg".into(), bodies("tablet"))
        .unwrap();
    assert_eq!(std::fs::read(fetched).unwrap(), bytes);

    // A resend keeps a new copy and deletes the old one.
    let resent = laptop
        .resend_folder_file(
            folder.clone(),
            "2026/holiday.jpg".into(),
            bodies("laptop"),
            65_536,
        )
        .unwrap();
    assert!(resent.kept_on_server);
    assert_eq!(laptop.kept_storage().unwrap().files, 1);
    laptop.sync_documents(0).unwrap();
    tablet.sync_documents(0).unwrap();
    std::fs::remove_dir_all(bodies("tablet")).unwrap();
    let fetched = tablet
        .fetch_folder_file(folder.clone(), "2026/holiday.jpg".into(), bodies("tablet"))
        .unwrap();
    assert_eq!(std::fs::read(fetched).unwrap(), bytes);

    // Removing it reaches the others and frees its storage. (The phone first picks
    // up the resend: a removal made at the same time as an edit loses to the edit.)
    phone.sync_documents(0).unwrap();
    assert_eq!(
        phone
            .remove_folder_files(folder.clone(), vec!["2026/holiday.jpg".into()])
            .unwrap(),
        1
    );
    assert_eq!(phone.kept_storage().unwrap().files, 0);
    phone.sync_documents(0).unwrap();
    laptop.sync_documents(0).unwrap();
    assert!(laptop.folder_files(folder.clone()).unwrap().is_empty());

    // A file kept by a device whose folder edit has not arrived yet survives a
    // prune with the usual grace period; one no folder lists is pruned.
    phone
        .add_folder_file(
            folder.clone(),
            source.to_string_lossy().into_owned(),
            "unsynced.jpg".into(),
            bodies("phone"),
            65_536,
        )
        .unwrap();
    assert_eq!(laptop.prune_kept_files(600).unwrap(), 0);
    assert_eq!(laptop.prune_kept_files(0).unwrap(), 1);
    assert_eq!(phone.kept_storage().unwrap().files, 0);

    // Deleting a folder deletes its kept bodies.
    phone
        .resend_folder_file(
            folder.clone(),
            "unsynced.jpg".into(),
            bodies("phone"),
            65_536,
        )
        .unwrap();
    assert_eq!(phone.kept_storage().unwrap().files, 1);
    phone.delete_document(folder).unwrap();
    assert_eq!(phone.kept_storage().unwrap().files, 0);
}

#[test]
fn a_directory_on_disk_follows_its_synced_folder() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("phone-disk", &url);
    let laptop = SharelyClient::new(database("laptop-disk")).unwrap();
    laptop.connect_server(url.clone()).unwrap();
    pair(&phone, &laptop);
    let root = std::env::temp_dir().join(format!("sharely-ffi-disk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (a, b) = (root.join("a"), root.join("b"));
    std::fs::create_dir_all(a.join("sub")).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let folder = phone.create_folder("Disk".into()).unwrap();
    let sync_a = || phone.sync_directory(folder.clone(), &a, &root.join("bodies-a"), |_| {});
    let sync_b = || laptop.sync_directory(folder.clone(), &b, &root.join("bodies-b"), |_| {});

    // More than one chunk, and an empty file.
    let big: Vec<u8> = (0..2_500_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(a.join("sub/big.bin"), &big).unwrap();
    std::fs::write(a.join("empty"), b"").unwrap();
    assert_eq!(sync_a().unwrap().uploaded, ["empty", "sub/big.bin"]);
    assert_eq!(sync_b().unwrap().downloaded, ["empty", "sub/big.bin"]);
    assert_eq!(std::fs::read(b.join("sub/big.bin")).unwrap(), big);
    // Bodies do not pile up beside the directory.
    for bodies in ["bodies-a", "bodies-b"] {
        assert_eq!(std::fs::read_dir(root.join(bodies)).unwrap().count(), 0);
    }

    // Both edit before either hears of the other: truly concurrent document edits.
    std::fs::write(a.join("empty"), b"edited on a").unwrap();
    std::fs::write(b.join("empty"), b"edited here on b").unwrap();
    let mut conflicts = Vec::new();
    std::thread::scope(|scope| {
        let (left, right) = (scope.spawn(sync_a), scope.spawn(sync_b));
        conflicts.extend(left.join().unwrap().unwrap().conflicts);
        conflicts.extend(right.join().unwrap().unwrap().conflicts);
    });
    for _ in 0..2 {
        conflicts.extend(sync_a().unwrap().conflicts);
        conflicts.extend(sync_b().unwrap().conflicts);
    }
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    for directory in [&a, &b] {
        let mut kept = [
            std::fs::read(directory.join("empty")).unwrap(),
            std::fs::read(directory.join(&conflicts[0])).unwrap(),
        ];
        kept.sort();
        assert_eq!(kept, [&b"edited here on b"[..], &b"edited on a"[..]]);
    }

    // A deletion travels too, and frees the server's copy.
    std::fs::remove_file(b.join("sub/big.bin")).unwrap();
    assert_eq!(sync_b().unwrap().deleted_in_folder, ["sub/big.bin"]);
    assert_eq!(sync_a().unwrap().deleted_on_disk, ["sub/big.bin"]);
    assert!(!a.join("sub").exists());
    // The edit that lost was stored too, and no entry names it any more.
    phone.prune_kept_files(0).unwrap();
    assert_eq!(phone.kept_storage().unwrap().files, 2);

    // Deleting the synced folder leaves the files on disk alone.
    phone.delete_document(folder.clone()).unwrap();
    phone.sync_documents(0).unwrap();
    assert!(sync_b().is_err());
    assert!(b.join("empty").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_full_kept_storage_falls_back_to_the_mailbox() {
    let Ok(database_url) = std::env::var("TEST_DATABASE_URL") else {
        return;
    };
    let Some((runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("phone-full", &url);
    let laptop = SharelyClient::new(database("laptop-full")).unwrap();
    laptop.connect_server(url.clone()).unwrap();
    pair(&phone, &laptop);
    let user_hex: String = phone
        .own_account()
        .unwrap()
        .unwrap()
        .user_id
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    // A plan that keeps at most 1000 bytes.
    runtime.block_on(async {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect(&database_url)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO billing_plans (id, limits_json, active)
             VALUES ('tiny-kept', '{\"kept_files_quota_bytes\":1000}'::jsonb, TRUE)
             ON CONFLICT (id) DO NOTHING",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO billing_entitlements (user_id, plan_id) VALUES ($1, 'tiny-kept')")
            .bind(&user_hex)
            .execute(&pool)
            .await
            .unwrap();
    });

    let directory = std::env::temp_dir().join(format!("sharely-ffi-full-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("big.bin");
    let bytes = vec![7u8; 5000];
    std::fs::write(&source, &bytes).unwrap();
    let folder = phone.create_folder("Full".into()).unwrap();
    let added = phone
        .add_folder_file(
            folder.clone(),
            source.to_string_lossy().into_owned(),
            "big.bin".into(),
            directory.join("phone").to_string_lossy().into_owned(),
            4096,
        )
        .unwrap();
    assert!(!added.kept_on_server);
    assert!(added.share_id.is_some());
    assert_eq!(phone.kept_storage().unwrap().quota_bytes, 1000);
    phone.sync_documents(0).unwrap();
    laptop.sync_documents(0).unwrap();
    let fetched = laptop
        .fetch_folder_file(
            folder,
            "big.bin".into(),
            directory.join("laptop").to_string_lossy().into_owned(),
        )
        .unwrap();
    assert_eq!(std::fs::read(fetched).unwrap(), bytes);
}

#[test]
fn contacts_are_added_and_verified_by_scanned_codes() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice = registered("alice-qr", &url);
    let bob = registered("bob-qr", &url);
    let carol = SharelyClient::new(database("carol-qr")).unwrap();
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let alice_code = hex(&alice.own_account().unwrap().unwrap().user_id);
    let carol_code = hex(&carol.device_info().public_key);

    // An account code adds every device of the account, verified by QR.
    let added = bob
        .add_contact_from_qr("Alice".into(), alice_code.clone())
        .unwrap();
    assert_eq!(added.verification, "qr");
    assert_eq!(added.devices.len(), 1);
    assert!(
        bob.add_contact_from_qr("Alice".into(), alice_code.clone())
            .is_err()
    );
    // A device key adds one device.
    let carol_contact = bob
        .add_contact_from_qr("Carol".into(), carol_code.clone())
        .unwrap();
    assert_eq!(carol_contact.verification, "qr");
    assert_eq!(carol_contact.devices[0].name, "Carol");
    // Anything else is refused.
    for bad in ["", "sharely-join:abc", "zz", &alice_code[..40]] {
        assert!(
            bob.add_contact_from_qr("X".into(), bad.into()).is_err(),
            "{bad}"
        );
    }

    // A contact added by pasting is upgraded by scanning its own code, and only
    // its own.
    let first_use = alice
        .add_account_contact(
            "Bob".into(),
            bob.own_account().unwrap().unwrap().user_id,
            false,
        )
        .unwrap();
    assert_eq!(first_use.verification, "first_use");
    assert!(
        alice
            .verify_contact_by_qr(first_use.contact_id.clone(), carol_code.clone())
            .is_err()
    );
    let bob_code = hex(&bob.own_account().unwrap().unwrap().user_id);
    assert_eq!(
        alice
            .verify_contact_by_qr(first_use.contact_id.clone(), bob_code)
            .unwrap()
            .verification,
        "qr"
    );
    // A device key of the contact's account verifies it too.
    let carol_only = alice
        .add_contact("Carol".into(), carol.device_info().public_key, false)
        .unwrap();
    assert_eq!(
        alice
            .verify_contact_by_qr(carol_only.contact_id, carol_code)
            .unwrap()
            .verification,
        "qr"
    );
}

/// One upload the platform service was asked to do.
#[derive(Debug, Clone)]
struct QueuedUpload {
    share_id: Vec<u8>,
    chunk_index: u32,
    staged_path: String,
    url: String,
}

/// Stands in for a background `URLSession` or WorkManager: it only records what
/// was queued, and the test decides when each upload runs and how it ends.
#[derive(Default)]
struct RecordingUploader {
    queued: std::sync::Mutex<Vec<QueuedUpload>>,
}

impl RecordingUploader {
    fn take(&self) -> Vec<QueuedUpload> {
        std::mem::take(&mut *self.queued.lock().unwrap())
    }
}

impl sharely_ffi::BackgroundUploader for RecordingUploader {
    fn enqueue(
        &self,
        share_id: Vec<u8>,
        chunk_index: u32,
        staged_path: String,
        url: String,
    ) -> Result<(), SharelyError> {
        self.queued.lock().unwrap().push(QueuedUpload {
            share_id,
            chunk_index,
            staged_path,
            url,
        });
        Ok(())
    }
}

/// Do the upload as the platform would: PUT the staged file, no token.
fn upload(server: &sharely_net::ServerClient, job: &QueuedUpload) {
    let ciphertext = std::fs::read(&job.staged_path).unwrap();
    server.put_signed_url(&job.url, &ciphertext).unwrap();
}

#[test]
fn a_background_send_survives_a_restart_and_reaches_the_contact() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice_db = database("alice-background");
    let alice = SharelyClient::new(alice_db.clone()).unwrap();
    alice.connect_server(url.clone()).unwrap();
    alice.create_account().unwrap();
    let bob = registered("bob-background", &url);
    let bob_contact = add_as_contact(&alice, &bob, "Bob");
    add_as_contact(&bob, &alice, "Alice");
    let http = sharely_net::ServerClient::new(&url).unwrap();

    let directory =
        std::env::temp_dir().join(format!("sharely-ffi-background-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let stage = directory.join("stage");
    std::fs::create_dir_all(&stage).unwrap();
    let source = directory.join("video.mov");
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i * 13 % 251) as u8).collect();
    std::fs::write(&source, &bytes).unwrap();
    let send = |client: &SharelyClient| {
        client.send_to_contact_in_background(
            source.to_string_lossy().into_owned(),
            65_536,
            bob_contact.clone(),
            stage.to_string_lossy().into_owned(),
        )
    };

    // Without an uploader nothing is staged.
    assert!(send(&alice).is_err());
    assert_eq!(std::fs::read_dir(&stage).unwrap().count(), 0);

    let uploader = std::sync::Arc::new(RecordingUploader::default());
    alice.set_background_uploader(uploader.clone()).unwrap();
    let sent = send(&alice).unwrap();
    assert_eq!(
        (sent.chunk_count, sent.uploaded_chunks, sent.state.as_str()),
        (5, 0, "uploading")
    );
    assert_eq!(sent.size_bytes, bytes.len() as u64 + 5 * 16);
    let jobs = uploader.take();
    assert_eq!(
        jobs.iter().map(|job| job.chunk_index).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4]
    );
    assert!(jobs.iter().all(|job| job.share_id == sent.share_id));
    // Signed URLs need no token, and a tampered one is refused.
    assert!(
        http.put_signed_url(&jobs[0].url.replace("op=put", "op=get"), b"x")
            .is_err()
    );

    // Two chunks get through; the third fails before reaching the server. Bob
    // sees nothing yet: the share is not complete.
    for job in &jobs[..2] {
        upload(&http, job);
        let info = alice
            .background_upload_finished(job.share_id.clone(), job.chunk_index, 200)
            .unwrap();
        assert_eq!(info.state, "uploading");
    }
    assert!(
        !std::path::Path::new(&jobs[0].staged_path).exists(),
        "uploaded chunk deleted"
    );
    let info = alice
        .background_upload_finished(sent.share_id.clone(), 2, 0)
        .unwrap();
    assert_eq!(
        (info.uploaded_chunks, info.state.as_str()),
        (2, "uploading")
    );
    assert!(
        uploader.take().is_empty(),
        "a network failure waits for resume"
    );
    // Or for a retry of just this send, which queues what is still missing.
    let retried = alice.retry_background_send(sent.share_id.clone()).unwrap();
    assert_eq!(
        (retried.uploaded_chunks, retried.state.as_str()),
        (2, "uploading")
    );
    assert_eq!(
        uploader
            .take()
            .iter()
            .map(|job| job.chunk_index)
            .collect::<Vec<_>>(),
        [2, 3, 4]
    );
    assert!(alice.retry_background_send(vec![0; 16]).is_err());
    assert!(bob.mailbox_inbox().unwrap().is_empty());

    // The app is stopped. On the next launch the send is still there, and resume
    // queues only the chunks the server does not have.
    drop(alice);
    let alice = SharelyClient::new(alice_db).unwrap();
    alice.connect_server(url.clone()).unwrap();
    let uploader = std::sync::Arc::new(RecordingUploader::default());
    alice.set_background_uploader(uploader.clone()).unwrap();
    let waiting = alice.background_sends().unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].uploaded_chunks, 2);
    let resumed = alice.resume_background_sends().unwrap();
    assert_eq!(resumed[0].state, "uploading");
    let jobs = uploader.take();
    assert_eq!(
        jobs.iter().map(|job| job.chunk_index).collect::<Vec<_>>(),
        [2, 3, 4]
    );

    // An expired URL (403) is replaced at once, for that chunk only.
    let info = alice
        .background_upload_finished(sent.share_id.clone(), 2, 403)
        .unwrap();
    assert_eq!(info.state, "uploading");
    let replaced = uploader.take();
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].chunk_index, 2);

    // The rest arrive, chunk 3 twice (harmless); the last report completes it.
    upload(&http, &jobs[3 - 2]);
    for job in [&replaced[0], &jobs[1], &jobs[2]] {
        upload(&http, job);
    }
    let mut last = None;
    for index in [3, 2, 3, 4] {
        last = Some(
            alice
                .background_upload_finished(sent.share_id.clone(), index, 204)
                .unwrap(),
        );
    }
    let last = last.unwrap();
    assert_eq!((last.uploaded_chunks, last.state.as_str()), (5, "complete"));
    assert!(alice.background_sends().unwrap().is_empty());
    assert_eq!(
        std::fs::read_dir(&stage).unwrap().count(),
        0,
        "staged files deleted"
    );
    assert!(
        alice
            .background_upload_finished(sent.share_id.clone(), 4, 200)
            .is_err(),
        "the send is gone"
    );

    // Bob gets the file intact, from Alice.
    let inbox = bob.mailbox_inbox().unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].sender_name.as_deref(), Some("Alice"));
    let received = directory.join("bob");
    let summary = bob
        .receive_from_mailbox(
            sent.share_id.clone(),
            received.to_string_lossy().into_owned(),
            None,
        )
        .unwrap();
    assert_eq!(std::fs::read(&summary.path).unwrap(), bytes);

    // It is in the history once, with what it was called before the restart.
    let history = alice.transfer_history(10).unwrap();
    assert_eq!(history.len(), 1);
    assert!(history[0].succeeded);
    assert_eq!(history[0].file_name, "video.mov");
    assert_eq!(history[0].size_bytes, bytes.len() as u64);
    assert_eq!(history[0].peer_name.as_deref(), Some("Bob"));
    assert_eq!(history[0].share_id, sent.share_id);

    // A cancelled send is withdrawn from the server and its files deleted; its
    // queued uploads now fail.
    let second = send(&alice).unwrap();
    let jobs = uploader.take();
    alice
        .cancel_background_send(second.share_id.clone())
        .unwrap();
    assert!(alice.background_sends().unwrap().is_empty());
    assert_eq!(std::fs::read_dir(&stage).unwrap().count(), 0);
    assert!(
        http.put_signed_url(&jobs[0].url, b"too late").is_err(),
        "share withdrawn"
    );
    assert!(
        alice
            .background_upload_finished(second.share_id, 0, 404)
            .is_err()
    );
    assert!(bob.mailbox_inbox().unwrap().is_empty());
}

#[test]
fn a_background_send_reaches_every_other_own_device() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("own-background-phone", &url);
    let directory =
        std::env::temp_dir().join(format!("sharely-ffi-own-background-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let stage = directory.join("stage");
    std::fs::create_dir_all(&stage).unwrap();
    let source = directory.join("notes.pdf");
    let bytes: Vec<u8> = (0..100_000u32).map(|i| (i * 11 % 253) as u8).collect();
    std::fs::write(&source, &bytes).unwrap();
    let uploader = Arc::new(RecordingUploader::default());
    phone.set_background_uploader(uploader.clone()).unwrap();
    let send = || {
        phone.send_to_own_devices_in_background(
            source.to_string_lossy().into_owned(),
            65_536,
            stage.to_string_lossy().into_owned(),
        )
    };

    // With no other device there is nobody to send to, and nothing is staged.
    assert!(send().is_err());
    assert_eq!(std::fs::read_dir(&stage).unwrap().count(), 0);
    assert!(uploader.take().is_empty());

    let others: Vec<_> = ["own-background-laptop", "own-background-tablet"]
        .into_iter()
        .map(|name| {
            let device = SharelyClient::new(database(name)).unwrap();
            device.connect_server(url.clone()).unwrap();
            pair(&phone, &device);
            device
        })
        .collect();
    let sent = send().unwrap();
    assert_eq!((sent.recipient_devices, sent.chunk_count), (2, 2));
    let http = sharely_net::ServerClient::new(&url).unwrap();
    let mut state = String::new();
    for job in uploader.take() {
        upload(&http, &job);
        state = phone
            .background_upload_finished(job.share_id, job.chunk_index, 200)
            .unwrap()
            .state;
    }
    assert_eq!(state, "complete");
    assert!(phone.background_sends().unwrap().is_empty());

    for (index, device) in others.iter().enumerate() {
        device.refresh_account().unwrap();
        let inbox = device.mailbox_inbox().unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].share_id, sent.share_id);
        let received = directory.join(format!("received-{index}"));
        let summary = device
            .receive_from_mailbox(
                sent.share_id.clone(),
                received.to_string_lossy().into_owned(),
                None,
            )
            .unwrap();
        assert_eq!(std::fs::read(&summary.path).unwrap(), bytes);
    }
    // The sender does not get its own copy.
    assert!(phone.mailbox_inbox().unwrap().is_empty());
}

#[test]
fn a_background_send_reaches_everyone_in_a_group() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice = registered("group-background-alice", &url);
    let friends = ["bob", "carol"].map(|name| {
        let friend = registered(&format!("group-background-{name}"), &url);
        let contact = add_as_contact(&alice, &friend, name);
        add_as_contact(&friend, &alice, "Alice");
        (friend, contact)
    });
    let contacts = friends.iter().map(|(_, contact)| contact.clone());
    let group = alice
        .create_contact_group("Friends".into(), contacts.collect())
        .unwrap();
    let directory = std::env::temp_dir().join(format!(
        "sharely-ffi-group-background-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    let stage = directory.join("stage");
    std::fs::create_dir_all(&stage).unwrap();
    let source = directory.join("invite.txt");
    std::fs::write(&source, b"party").unwrap();
    let uploader = std::sync::Arc::new(RecordingUploader::default());
    alice.set_background_uploader(uploader.clone()).unwrap();
    let send = |group_id| {
        alice.send_to_group_in_background(
            source.to_string_lossy().into_owned(),
            65_536,
            group_id,
            stage.to_string_lossy().into_owned(),
        )
    };
    assert!(send(vec![7; 16]).is_err(), "no such group");
    assert_eq!(std::fs::read_dir(&stage).unwrap().count(), 0);

    let sent = send(group.group_id).unwrap();
    assert_eq!((sent.recipient_devices, sent.chunk_count), (2, 1));
    // Queued is not sent: the history waits for the outcome.
    assert!(alice.transfer_history(10).unwrap().is_empty());
    let http = sharely_net::ServerClient::new(&url).unwrap();
    let jobs = uploader.take();
    upload(&http, &jobs[0]);
    let info = alice
        .background_upload_finished(sent.share_id.clone(), 0, 200)
        .unwrap();
    assert_eq!(info.state, "complete");
    let history = alice.transfer_history(10).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].peer_name.as_deref(), Some("Friends"));
    for (friend, _) in &friends {
        let received = directory.join("in").join(friend.device_info().name);
        let summary = friend
            .receive_from_mailbox(
                sent.share_id.clone(),
                received.to_string_lossy().into_owned(),
                None,
            )
            .unwrap();
        assert_eq!(std::fs::read(&summary.path).unwrap(), b"party");
    }
    let _ = std::fs::remove_dir_all(&directory);
}

/// The push registration the server holds for a device, as `(platform, token)`.
fn push_registration(
    runtime: &tokio::runtime::Runtime,
    device_id: &[u8],
) -> Option<(String, String)> {
    let database_url = std::env::var("TEST_DATABASE_URL").unwrap();
    runtime.block_on(async {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect(&database_url)
            .await
            .unwrap();
        sqlx::query_as::<_, (String, String)>(
            "SELECT platform, token FROM push_registrations WHERE device_id = $1",
        )
        .bind(device_id)
        .fetch_optional(&pool)
        .await
        .unwrap()
    })
}

#[test]
fn push_tokens_are_registered_replaced_and_dropped_with_the_device() {
    let Some((runtime, url)) = start_server() else {
        return;
    };
    let pushed =
        |client: &SharelyClient| push_registration(&runtime, &client.device_info().device_id);

    // A server and an account are needed first.
    let loose = SharelyClient::new(database("push-loose")).unwrap();
    assert!(loose.register_push_token("fcm".into(), "t".into()).is_err());
    loose.connect_server(url.clone()).unwrap();
    assert!(loose.register_push_token("fcm".into(), "t".into()).is_err());

    let phone = registered("push-phone", &url);
    // Bad values are refused before anything is sent.
    for (platform, token) in [
        ("gcm", "token".to_string()),
        ("fcm", String::new()),
        ("apns", "x".repeat(4097)),
    ] {
        assert!(matches!(
            phone.register_push_token(platform.into(), token),
            Err(SharelyError::Operation(_))
        ));
    }
    assert_eq!(pushed(&phone), None);

    // Registering again replaces the token, as after the platform rotated it.
    phone
        .register_push_token("fcm".into(), "first-token".into())
        .unwrap();
    phone
        .register_push_token("fcm".into(), "rotated-token".into())
        .unwrap();
    assert_eq!(pushed(&phone), Some(("fcm".into(), "rotated-token".into())));

    // Unregistering stops wake-ups, and doing it twice is harmless.
    phone.unregister_push_token().unwrap();
    phone.unregister_push_token().unwrap();
    assert_eq!(pushed(&phone), None);

    // A removed device's token is dropped; the others keep theirs.
    let tablet = SharelyClient::new(database("push-tablet")).unwrap();
    tablet.connect_server(url.clone()).unwrap();
    pair(&phone, &tablet);
    phone
        .register_push_token("fcm".into(), "phone-token".into())
        .unwrap();
    tablet
        .register_push_token("apns".into(), "tablet-token".into())
        .unwrap();
    assert_eq!(
        pushed(&tablet),
        Some(("apns".into(), "tablet-token".into()))
    );
    phone.revoke_device(tablet.device_info().device_id).unwrap();
    assert_eq!(pushed(&tablet), None);
    assert!(
        tablet
            .register_push_token("apns".into(), "again".into())
            .is_err(),
        "a removed device cannot register again"
    );
    assert_eq!(pushed(&tablet), None);
    assert_eq!(pushed(&phone), Some(("fcm".into(), "phone-token".into())));

    // Deleting the account drops the token too.
    phone.delete_account().unwrap();
    assert_eq!(pushed(&phone), None);
}

#[test]
fn presence_and_signals_reach_only_known_devices() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("presence-phone", &url);
    let laptop = SharelyClient::new(database("presence-laptop")).unwrap();
    laptop.connect_server(url.clone()).unwrap();
    pair(&phone, &laptop);
    let bob = registered("presence-bob", &url);
    let stranger = registered("presence-stranger", &url);
    let phone_id = phone.device_info().device_id;
    let laptop_id = laptop.device_info().device_id;
    let bob_id = bob.device_info().device_id;
    let bob_contact = add_as_contact(&phone, &bob, "Bob");
    add_as_contact(&bob, &phone, "Alice");
    // The stranger saves the phone, but the phone does not know the stranger.
    add_as_contact(&stranger, &phone, "Alice");

    // Presence: published, read by known devices only, then withdrawn.
    assert!(
        phone.publish_presence(None, vec![], 10).is_err(),
        "too short"
    );
    assert!(
        phone
            .publish_presence(Some("ftp://relay".into()), vec![], 300)
            .is_err()
    );
    assert_eq!(laptop.device_presence(phone_id.clone()).unwrap(), None);
    phone
        .publish_presence(
            Some("https://relay.example".into()),
            vec!["192.0.2.1:4433".into()],
            300,
        )
        .unwrap();
    let seen = laptop.device_presence(phone_id.clone()).unwrap().unwrap();
    assert_eq!(seen.relay_url.as_deref(), Some("https://relay.example"));
    assert_eq!(seen.endpoints, vec!["192.0.2.1:4433".to_string()]);
    assert!(bob.device_presence(phone_id.clone()).unwrap().is_some());
    assert!(
        laptop
            .device_presence(stranger.device_info().device_id)
            .is_err(),
        "unknown device"
    );
    phone.withdraw_presence().unwrap();
    assert_eq!(laptop.device_presence(phone_id.clone()).unwrap(), None);

    // Signals from an own device and a contact arrive once, with their sender.
    assert!(phone.receive_signals().unwrap().is_empty());
    laptop
        .send_signal(
            phone_id.clone(),
            "iroh.ticket".into(),
            b"from laptop".to_vec(),
        )
        .unwrap();
    bob.send_signal(phone_id.clone(), "iroh.ticket".into(), b"from bob".to_vec())
        .unwrap();
    stranger
        .send_signal(phone_id.clone(), "iroh.ticket".into(), b"spam".to_vec())
        .unwrap();
    let signals = phone.receive_signals().unwrap();
    assert_eq!(signals.len(), 2, "the stranger's signal is dropped");
    assert_eq!(signals[0].sender_device_id, laptop_id);
    assert_eq!(signals[0].contact_id, None);
    assert_eq!(signals[0].body, b"from laptop");
    assert_eq!(signals[1].sender_device_id, bob_id);
    assert_eq!(signals[1].contact_id, Some(bob_contact));
    assert_eq!(signals[1].kind, "iroh.ticket");
    assert!(phone.receive_signals().unwrap().is_empty());

    // Sending is refused to unknown devices and with a bad kind or body.
    assert!(
        phone
            .send_signal(stranger.device_info().device_id, "x".into(), vec![])
            .is_err()
    );
    assert!(
        phone
            .send_signal(laptop_id.clone(), "Not OK".into(), vec![])
            .is_err()
    );
    assert!(
        phone
            .send_signal(laptop_id, "big".into(), vec![0; 16 * 1024 + 1])
            .is_err()
    );
}

/// Copies of a device's queued signals, or put copies back in its queue, as a
/// server that replays old signals would.
fn queued_signals(
    runtime: &tokio::runtime::Runtime,
    recipient: &str,
    replay: &[(String, String, serde_json::Value)],
) -> Vec<(String, String, serde_json::Value)> {
    let database_url = std::env::var("TEST_DATABASE_URL").unwrap();
    runtime.block_on(async {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect(&database_url)
            .await
            .unwrap();
        for (sender, kind, payload) in replay {
            sqlx::query(
                "INSERT INTO relay_signals (recipient_device_id, sender_device_id, kind, payload)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(recipient)
            .bind(sender)
            .bind(kind)
            .bind(payload)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query_as(
            "SELECT sender_device_id, kind, payload FROM relay_signals
             WHERE recipient_device_id = $1 ORDER BY signal_id",
        )
        .bind(recipient)
        .fetch_all(&pool)
        .await
        .unwrap()
    })
}

#[test]
fn a_replayed_signal_is_dropped_even_after_a_restart() {
    let Some((runtime, url)) = start_server() else {
        return;
    };
    let phone_db = database("replay-phone");
    let phone = SharelyClient::new(phone_db.clone()).unwrap();
    phone.connect_server(url.clone()).unwrap();
    phone.create_account().unwrap();
    let laptop = SharelyClient::new(database("replay-laptop")).unwrap();
    laptop.connect_server(url.clone()).unwrap();
    pair(&phone, &laptop);
    let phone_id = phone.device_info().device_id;
    let recipient: String = phone_id.iter().map(|byte| format!("{byte:02x}")).collect();

    laptop
        .send_signal(phone_id.clone(), "test.once".into(), b"first".to_vec())
        .unwrap();
    let copies = queued_signals(&runtime, &recipient, &[]);
    assert_eq!(copies.len(), 1);
    assert_eq!(phone.receive_signals().unwrap().len(), 1);

    // The server offers the same signed signal again.
    assert_eq!(queued_signals(&runtime, &recipient, &copies).len(), 1);
    assert!(phone.receive_signals().unwrap().is_empty());
    assert!(
        queued_signals(&runtime, &recipient, &[]).is_empty(),
        "the replay is cleared from the queue"
    );

    // And once more after the app restarts.
    drop(phone);
    let phone = SharelyClient::new(phone_db).unwrap();
    phone.connect_server(url).unwrap();
    queued_signals(&runtime, &recipient, &copies);
    assert!(phone.receive_signals().unwrap().is_empty());

    // A new signal with the same contents a moment later is not a replay.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    laptop
        .send_signal(phone_id, "test.once".into(), b"first".to_vec())
        .unwrap();
    assert_eq!(phone.receive_signals().unwrap().len(), 1);
}

/// Wait for a `sharely.receive` signal, then receive over the internet.
fn receive_when_asked(
    client: std::sync::Arc<SharelyClient>,
    output: std::path::PathBuf,
) -> std::thread::JoinHandle<Result<sharely_ffi::ShareSummary, sharely_ffi::SharelyError>> {
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let asked = client
                .receive_signals()
                .unwrap()
                .into_iter()
                .any(|signal| signal.kind == sharely_ffi::RECEIVE_SIGNAL_KIND);
            if asked {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "no receive signal");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        client.receive_file_over_internet(output.to_string_lossy().into_owned(), 30, None)
    })
}

#[test]
fn a_file_crosses_the_internet_to_an_own_device_and_a_contact() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("internet-phone", &url);
    let laptop = SharelyClient::new(database("internet-laptop")).unwrap();
    laptop.connect_server(url.clone()).unwrap();
    pair(&phone, &laptop);
    let bob = registered("internet-bob", &url);
    let stranger = registered("internet-stranger", &url);
    let bob_contact = add_as_contact(&phone, &bob, "Bob");
    add_as_contact(&bob, &phone, "Alice");
    // Loopback, no relays: the test needs no internet access.
    let direct = sharely_ffi::InternetMode::Direct {
        bind_address: "127.0.0.1:0".into(),
    };
    for client in [&phone, &laptop, &bob, &stranger] {
        client.set_internet_mode(direct.clone()).unwrap();
    }
    assert!(
        phone
            .set_internet_mode(sharely_ffi::InternetMode::Direct {
                bind_address: "nowhere".into()
            })
            .is_err()
    );

    let source = std::env::temp_dir().join(format!("sharely-internet-{}", std::process::id()));
    let body: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(&source, &body).unwrap();
    let source_path = source.to_string_lossy().into_owned();

    // To another device of the account.
    let inbox = std::env::temp_dir().join(format!("sharely-internet-in-{}", std::process::id()));
    let receiving = receive_when_asked(laptop.clone(), inbox.clone());
    let sent = phone
        .send_file_over_internet(
            source_path.clone(),
            64 * 1024,
            laptop.device_info().device_id,
            30,
            None,
        )
        .unwrap();
    let received = receiving.join().unwrap().unwrap();
    assert_eq!(sent.share_id, received.share_id);
    assert_eq!(sent.chunk_count, 5);
    assert_eq!(sent.peer_device_id, laptop.device_info().device_id);
    assert_eq!(received.peer_device_id, phone.device_info().device_id);
    // Saved under the sender's file name.
    let saved = inbox.join(source.file_name().unwrap());
    assert_eq!(received.path, saved.to_string_lossy());
    assert_eq!(std::fs::read(&saved).unwrap(), body);
    // Both ends keep it in their history.
    let kept = &phone.transfer_history(1).unwrap()[0];
    assert_eq!(
        (kept.direction, kept.route, kept.succeeded),
        (
            sharely_ffi::TransferDirection::Sent,
            sharely_ffi::TransferRoute::Internet,
            true
        )
    );
    assert_eq!(kept.size_bytes, body.len() as u64);
    assert_eq!(kept.peer_device_id, laptop.device_info().device_id);
    let kept = &laptop.transfer_history(1).unwrap()[0];
    assert_eq!(
        (kept.direction, kept.route),
        (
            sharely_ffi::TransferDirection::Received,
            sharely_ffi::TransferRoute::Internet
        )
    );
    assert_eq!(kept.path.as_deref(), Some(received.path.as_str()));
    // The receiver withdrew its presence once done.
    assert_eq!(
        phone
            .device_presence(laptop.device_info().device_id)
            .unwrap(),
        None
    );

    // To a contact's device, which names the sender.
    let bob_inbox =
        std::env::temp_dir().join(format!("sharely-internet-bob-{}", std::process::id()));
    let receiving = receive_when_asked(bob.clone(), bob_inbox.clone());
    let sent = phone
        .send_file_over_internet(
            source_path.clone(),
            64 * 1024,
            bob.device_info().device_id,
            30,
            None,
        )
        .unwrap();
    let received = receiving.join().unwrap().unwrap();
    assert_eq!(sent.share_id, received.share_id);
    assert_eq!(sent.peer_contact_name.as_deref(), Some("Bob"));
    assert_eq!(received.peer_contact_name.as_deref(), Some("Alice"));
    assert!(!bob_contact.is_empty());

    // Unknown devices are refused before anything is sent, and a sender gives up
    // when the device never starts receiving.
    let unknown = phone
        .send_file_over_internet(
            source_path.clone(),
            64 * 1024,
            stranger.device_info().device_id,
            5,
            None,
        )
        .unwrap_err();
    assert!(
        unknown
            .to_string()
            .contains("not one of this account's devices")
    );
    assert!(
        phone
            .send_file_over_internet(
                source_path.clone(),
                64 * 1024,
                phone.device_info().device_id,
                5,
                None
            )
            .is_err()
    );
    assert!(
        phone
            .send_file_over_internet(
                source_path.clone(),
                64 * 1024,
                laptop.device_info().device_id,
                0,
                None
            )
            .is_err(),
        "wait out of range"
    );
    let started = std::time::Instant::now();
    assert!(
        phone
            .send_file_over_internet(
                source_path.clone(),
                64 * 1024,
                laptop.device_info().device_id,
                2,
                None
            )
            .is_err()
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    // The unanswered request is still queued for the laptop; drop it.
    laptop.receive_signals().unwrap();

    // A receiver that nobody calls gives up and withdraws its presence.
    assert!(
        laptop
            .receive_file_over_internet(inbox.to_string_lossy().into_owned(), 1, None)
            .is_err()
    );
    assert_eq!(
        phone
            .device_presence(laptop.device_info().device_id)
            .unwrap(),
        None
    );
    // The stranger, unknown to the phone, cannot get a share in: the phone's
    // receiver accepts only its own devices and contacts.
    let phone_inbox =
        std::env::temp_dir().join(format!("sharely-internet-phone-{}", std::process::id()));
    let phone_receiving = {
        let phone = phone.clone();
        let phone_inbox = phone_inbox.clone();
        std::thread::spawn(move || {
            phone.receive_file_over_internet(phone_inbox.to_string_lossy().into_owned(), 8, None)
        })
    };
    add_as_contact(&stranger, &phone, "Alice");
    let pushed = stranger.send_file_over_internet(
        source_path.clone(),
        64 * 1024,
        phone.device_info().device_id,
        8,
        None,
    );
    assert!(pushed.is_err());
    let refused = phone_receiving.join().unwrap().unwrap_err();
    assert!(
        refused.to_string().contains("not trusted"),
        "refused for the wrong reason: {refused}"
    );

    // Either side can stop while it waits for the other, at once.
    let started = std::time::Instant::now();
    let watch = TransferWatch::new(None);
    let stop = |watch: &Arc<TransferWatch>| {
        let watch = watch.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            watch.cancel();
        })
    };
    let stopping = stop(&watch);
    assert!(matches!(
        laptop.receive_file_over_internet(
            inbox.to_string_lossy().into_owned(),
            60,
            Some(watch.clone())
        ),
        Err(SharelyError::Cancelled(_))
    ));
    stopping.join().unwrap();
    assert_eq!(
        phone
            .device_presence(laptop.device_info().device_id)
            .unwrap(),
        None
    );
    let watch = TransferWatch::new(None);
    let stopping = stop(&watch);
    assert!(matches!(
        phone.send_file_over_internet(
            source_path.clone(),
            64 * 1024,
            laptop.device_info().device_id,
            60,
            Some(watch.clone())
        ),
        Err(SharelyError::Cancelled(_))
    ));
    stopping.join().unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(20));

    let _ = std::fs::remove_file(&source);
    let _ = std::fs::remove_dir_all(&inbox);
    let _ = std::fs::remove_dir_all(&bob_inbox);
    let _ = std::fs::remove_dir_all(&phone_inbox);
}

/// Records progress, and cancels its watch once `cancel_after` chunks are in.
struct Recorder {
    seen: Mutex<Vec<u32>>,
    cancel_after: Option<u32>,
    watch: OnceLock<Arc<TransferWatch>>,
}

impl TransferListener for Recorder {
    fn progress(&self, progress: TransferProgress) {
        self.seen.lock().unwrap().push(progress.chunks_done);
        if self
            .cancel_after
            .is_some_and(|after| progress.chunks_done >= after)
        {
            self.watch.get().unwrap().cancel();
        }
    }
}

fn watched(cancel_after: Option<u32>) -> (Arc<Recorder>, Arc<TransferWatch>) {
    let recorder = Arc::new(Recorder {
        seen: Mutex::default(),
        cancel_after,
        watch: OnceLock::new(),
    });
    let watch = TransferWatch::new(Some(recorder.clone()));
    recorder.watch.set(watch.clone()).ok().unwrap();
    (recorder, watch)
}

/// Pauses its watch once a chunk is in.
struct Pauser {
    chunks: std::sync::atomic::AtomicU32,
    watch: OnceLock<Arc<TransferWatch>>,
}

impl TransferListener for Pauser {
    fn progress(&self, progress: TransferProgress) {
        let before = self.chunks.swap(progress.chunks_done, Ordering::SeqCst);
        if progress.chunks_done == 1 && before == 0 {
            self.watch.get().unwrap().set_paused(true);
        }
    }
}

#[test]
fn a_paused_transfer_leaves_the_rest_of_the_app_usable() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice = registered("alice-pause", &url);
    let bob = registered("bob-pause", &url);
    let bob_contact = add_as_contact(&alice, &bob, "Bob");
    add_as_contact(&bob, &alice, "Alice");
    let directory = std::env::temp_dir().join(format!("sharely-ffi-pause-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("video.bin");
    std::fs::write(&source, vec![7u8; 300_000]).unwrap();
    let sent = alice
        .send_to_contact_via_mailbox(source.to_string_lossy().into_owned(), 65_536, bob_contact)
        .unwrap();

    let pauser = Arc::new(Pauser {
        chunks: Default::default(),
        watch: OnceLock::new(),
    });
    let watch = TransferWatch::new(Some(pauser.clone()));
    pauser.watch.set(watch.clone()).ok().unwrap();
    let output = directory.join("bob").to_string_lossy().into_owned();
    std::thread::scope(|scope| {
        let receiving =
            scope.spawn(|| bob.receive_from_mailbox(sent.share_id, output, Some(watch.clone())));
        while !watch.is_paused() {
            assert!(!receiving.is_finished());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(pauser.chunks.load(Ordering::SeqCst), 1);
        // Neither reading nor writing waits for it.
        let asked = std::time::Instant::now();
        assert_eq!(bob.list_contacts().unwrap().len(), 1);
        bob.clear_transfer_history().unwrap();
        assert!(asked.elapsed() < std::time::Duration::from_secs(2));
        watch.set_paused(false);
        let summary = receiving.join().unwrap().unwrap();
        assert_eq!(std::fs::read(summary.path).unwrap(), vec![7u8; 300_000]);
    });

    // The server counts it for the account, whichever device it was.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let history = loop {
        let history = bob.account_history(None).unwrap();
        if !history.transfers.is_empty() {
            break history;
        }
        assert!(std::time::Instant::now() < until, "not counted");
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert_eq!(history.transfers[0].direction, "received");
    assert_eq!(history.transfers[0].size_bytes, 300_000);
    assert!(!history.more);
    let older = bob.account_history(Some(history.transfers[0].id)).unwrap();
    assert!(older.transfers.is_empty());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_cancelled_mailbox_download_resumes_where_it_stopped() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let alice = registered("alice-cancel", &url);
    let bob = registered("bob-cancel", &url);
    let bob_contact = add_as_contact(&alice, &bob, "Bob");
    add_as_contact(&bob, &alice, "Alice");

    let directory =
        std::env::temp_dir().join(format!("sharely-ffi-mailbox-cancel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("video.bin");
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i * 13 % 251) as u8).collect();
    std::fs::write(&source, &bytes).unwrap();
    let sent = alice
        .send_to_contact_via_mailbox(source.to_string_lossy().into_owned(), 65_536, bob_contact)
        .unwrap();
    assert_eq!(sent.chunk_count, 5);
    let output = directory.join("bob").to_string_lossy().into_owned();

    // Cancelled once two chunks are in.
    let (first, watch) = watched(Some(2));
    let error = bob
        .receive_from_mailbox(sent.share_id.clone(), output.clone(), Some(watch))
        .unwrap_err();
    assert!(matches!(error, SharelyError::Cancelled(_)), "{error:?}");
    assert_eq!(*first.seen.lock().unwrap(), vec![0, 1, 2]);
    // Still in the inbox: it was not marked downloaded.
    assert_eq!(bob.mailbox_inbox().unwrap().len(), 1);

    // The next attempt starts from the two chunks already held.
    let (second, watch) = watched(None);
    let summary = bob
        .receive_from_mailbox(sent.share_id, output, Some(watch))
        .unwrap();
    assert_eq!(*second.seen.lock().unwrap(), vec![2, 3, 4, 5]);
    assert_eq!(std::fs::read(&summary.path).unwrap(), bytes);

    // History shows the cancelled attempt, then the one that worked.
    let history = bob.transfer_history(10).unwrap();
    assert!(
        history.iter().any(|entry| !entry.succeeded
            && entry.error.as_deref() == Some("the transfer was cancelled")),
        "{history:?}"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn purchases_go_through_the_server_and_nothing_is_granted_locally() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let client = registered("no-payments", &url);
    // Without providers nothing is for sale and nothing can be bought.
    let options = client.purchase_options().unwrap();
    assert!(!options.card_checkout);
    assert_eq!(options.play, None);
    assert_eq!(options.storekit, None);
    assert!(matches!(
        client.checkout_url(),
        Err(SharelyError::Operation(_))
    ));
    assert!(matches!(
        client.submit_purchase("play".into(), "any-token-at-all".into()),
        Err(SharelyError::Operation(_))
    ));
    assert!(
        client
            .submit_purchase("checkout".into(), "token".into())
            .is_err()
    );
    assert_eq!(client.fetch_entitlement().unwrap().plan_id, "free");
}

#[test]
fn card_checkout_opens_a_stripe_session_for_the_account() {
    let Some((_runtime, url)) = start_server_with(|stripe| PaymentConfig {
        stripe: Some(StripeConfig {
            secret_key: "sk_test_ffi".into(),
            webhook_secret: "whsec_test_ffi_secret".into(),
            price_id: "price_ffi_test".into(),
            success_url: "https://sharely.example/done".into(),
            cancel_url: "https://sharely.example/plans".into(),
            portal_return_url: "https://sharely.example/plans".into(),
            api_base: stripe.into(),
        }),
        ..PaymentConfig::default()
    }) else {
        return;
    };
    let client = registered("card-checkout", &url);
    assert!(client.purchase_options().unwrap().card_checkout);
    assert_eq!(
        client.checkout_url().unwrap(),
        "https://checkout.stripe.com/c/pay/cs_test_ffi"
    );
    // Nobody has paid by card yet, so there is no portal to open.
    assert!(client.billing_portal_url().is_err());
}

/// What another device wrote while the user was typing stays when the user saves.
#[test]
fn saving_a_note_keeps_what_arrived_while_typing() {
    let Some((_runtime, url)) = start_server() else {
        return;
    };
    let phone = registered("typing-phone", &url);
    let tablet = SharelyClient::new(database("typing-tablet")).unwrap();
    tablet.connect_server(url).unwrap();
    pair(&phone, &tablet);

    let note = phone.create_note("Shopping".into()).unwrap();
    phone
        .set_note_text(note.clone(), "milk\neggs".into())
        .unwrap();
    phone.sync_documents(0).unwrap();
    tablet.sync_documents(0).unwrap();

    // The phone's editor opens; the tablet's edit arrives before the phone saves.
    let base = phone.note_text(note.clone()).unwrap();
    let typed = base.replace("milk", "oat milk");
    tablet
        .set_note_text(note.clone(), "milk\neggs\ntea".into())
        .unwrap();
    tablet.sync_documents(0).unwrap();
    phone.sync_documents(0).unwrap();
    let now = phone.save_note_text(note.clone(), base, typed).unwrap();
    assert_eq!(now, "oat milk\neggs\ntea");
    phone.sync_documents(0).unwrap();
    tablet.sync_documents(0).unwrap();
    for device in [&phone, &tablet] {
        assert_eq!(device.note_text(note.clone()).unwrap(), now);
    }
}
