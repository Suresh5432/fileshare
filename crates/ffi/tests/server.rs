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
    assert_eq!(mine.url, None);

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
    assert!(error.to_string().contains("active link limit"), "{error}");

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
    assert!(tablet.refresh_account().is_err());
    watch.sync_documents(0).unwrap();
    assert_eq!(watch.note_text(note.clone()).unwrap(), "secret plan");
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
    bob.receive_from_mailbox(
        sent.share_id.clone(),
        received.to_string_lossy().into_owned(),
    )
    .unwrap();
    let hex: String = sent.share_id.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        std::fs::read(received.join(format!("share-{hex}"))).unwrap(),
        bytes
    );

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
