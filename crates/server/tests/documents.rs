//! Synced documents against a real PostgreSQL. Needs TEST_DATABASE_URL.

use axum::Router;
use axum::http::{Method, StatusCode};
use crypto::chain::{append, device_record, possession_proof, verify_chain};
use crypto::keys::DeviceKeys;
use proto::{ChainEntry, ChainOp};
use serde_json::Value;
use sharely_core::ShareEngine;
use sharely_core::documents::{DocKind, FileEntry, OpOutcome};
use sharely_server::accounts::{hex, unhex};
use sharely_server::{AppState, router};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

mod common;
use common::*;

struct Device {
    engine: ShareEngine,
    keys: DeviceKeys,
    token: String,
}

fn local(name: &str) -> (ShareEngine, DeviceKeys) {
    let path = std::env::temp_dir().join(format!(
        "sharely-server-docs-{name}-{}.sqlite",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let engine = ShareEngine::open(&path).unwrap();
    let keys = engine
        .load_or_create_identity(
            name,
            |seed| Ok(seed.to_vec()),
            |sealed| Ok(Zeroizing::new(sealed.to_vec())),
        )
        .unwrap()
        .keys;
    (engine, keys)
}

fn add(chain: &mut Vec<ChainEntry>, signer: &DeviceKeys, new: &DeviceKeys) {
    let user_id = verify_chain(chain).unwrap().user_id;
    let device = device_record(new, "device");
    let possession = possession_proof(new, &user_id, &device).unwrap();
    chain.push(append(chain, signer, ChainOp::Add { device, possession }, 2).unwrap());
}

async fn put_chain(app: &Router, chain: &[ChainEntry]) {
    let path = format!(
        "/v1/accounts/{}/chain",
        hex(&verify_chain(chain).unwrap().user_id)
    );
    let (status, body) = call(app, Method::PUT, &path, None, Some(chain_json(chain))).await;
    assert!(status.is_success(), "{body}");
}

async fn join(
    app: &Router,
    chain: &[ChainEntry],
    (engine, keys): (ShareEngine, DeviceKeys),
) -> Device {
    engine.set_own_chain(&keys, chain).unwrap();
    let token = login(app, &keys).await.1.unwrap();
    Device {
        engine,
        keys,
        token,
    }
}

/// What an app does to upload: post every pending op, in order.
async fn push(app: &Router, device: &Device) -> Vec<StatusCode> {
    let mut statuses = Vec::new();
    for op in device.engine.pending_sync_ops().unwrap() {
        let mut uri = format!("/v1/sync/docs/{}/ops", hex(&op.doc_id));
        if let Some(through) = op.snapshot_through {
            uri.push_str(&format!("?snapshot_through={through}"));
        }
        let (status, _) = call_bytes(app, Method::POST, &uri, Some(&device.token), op.item).await;
        if status == StatusCode::CREATED {
            device.engine.mark_sync_op_posted(op.id).unwrap();
        }
        statuses.push(status);
    }
    statuses
}

/// What an app does to download: changed documents, then their ops in pages.
async fn pull(app: &Router, device: &Device) -> Vec<OpOutcome> {
    let cursor = device.engine.sync_cursor().unwrap();
    let (status, changes) = call(
        app,
        Method::GET,
        &format!("/v1/sync/changes?after={cursor}"),
        Some(&device.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let mut outcomes = Vec::new();
    for doc in changes["docs"].as_array().unwrap() {
        let doc_hex = doc["doc_id"].as_str().unwrap();
        let doc_id: [u8; 16] = unhex(doc_hex).unwrap().try_into().unwrap();
        loop {
            let after = device.engine.document_last_seq(&doc_id).unwrap();
            let (status, page) = call(
                app,
                Method::GET,
                &format!("/v1/sync/docs/{doc_hex}/ops?after={after}&limit=2"),
                Some(&device.token),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            for op in page["ops"].as_array().unwrap() {
                let seq = op["seq"].as_u64().unwrap();
                let item = unhex(op["op"].as_str().unwrap()).unwrap();
                outcomes.push(
                    device
                        .engine
                        .accept_sync_op(&device.keys, &doc_id, seq, &item)
                        .unwrap(),
                );
            }
            if page["more"] != Value::Bool(true) {
                break;
            }
        }
    }
    device
        .engine
        .set_sync_cursor(changes["cursor"].as_u64().unwrap())
        .unwrap();
    outcomes
}

#[tokio::test]
async fn three_devices_converge_through_the_server() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()));
    let locals = [
        local("laptop"),
        local("phone"),
        local("tablet"),
        local("watch"),
    ];
    let [l, p, t, w] = locals;
    let mut chain = new_account(&app, &l.1).await;
    add(&mut chain, &l.1, &p.1);
    add(&mut chain, &l.1, &t.1);
    put_chain(&app, &chain).await;
    let laptop = join(&app, &chain, l).await;
    let phone = join(&app, &chain, p).await;
    let tablet = join(&app, &chain, t).await;
    let devices = [&laptop, &phone, &tablet];

    let note = laptop
        .engine
        .create_document(&laptop.keys, DocKind::Note, "Trip")
        .unwrap();
    laptop
        .engine
        .edit_document(&laptop.keys, &note, |doc| doc.set_text("Pack bags"))
        .unwrap();
    let folder = laptop
        .engine
        .create_document(&laptop.keys, DocKind::Folder, "Photos")
        .unwrap();
    let started = Instant::now();
    laptop
        .engine
        .edit_document(&laptop.keys, &folder, |doc| {
            for n in 0..1000u64 {
                let entry = FileEntry {
                    size: 1000 + n,
                    content_hash: *blake3::hash(&n.to_le_bytes()).as_bytes(),
                    share_id: None,
                    kept: None,
                    modified: 1_766_000_000 + n,
                };
                doc.put_file(&format!("2026/trip/img_{n:04}.jpg"), &entry)?;
            }
            Ok(())
        })
        .unwrap();
    assert!(
        push(&app, &laptop)
            .await
            .iter()
            .all(|s| *s == StatusCode::CREATED)
    );

    // The phone waits on the change feed and wakes when the laptop edits.
    pull(&app, &phone).await;
    pull(&app, &tablet).await;
    assert_eq!(
        tablet
            .engine
            .document(&folder)
            .unwrap()
            .files()
            .unwrap()
            .len(),
        1000
    );
    let waiting = {
        let (app, token, cursor) = (
            app.clone(),
            phone.token.clone(),
            phone.engine.sync_cursor().unwrap(),
        );
        tokio::spawn(async move {
            let (_, changes) = call(
                &app,
                Method::GET,
                &format!("/v1/sync/changes?after={cursor}&wait=10"),
                Some(&token),
                None,
            )
            .await;
            (changes, Instant::now())
        })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;

    // Concurrent edits on all three, while each is offline.
    laptop
        .engine
        .edit_document(&laptop.keys, &note, |doc| doc.splice_text(0, 0, "Friday: "))
        .unwrap();
    phone
        .engine
        .edit_document(&phone.keys, &note, |doc| {
            doc.set_text("Pack bags and passports")
        })
        .unwrap();
    tablet
        .engine
        .edit_document(&tablet.keys, &folder, |doc| {
            doc.remove_file("2026/trip/img_0000.jpg")?;
            Ok(())
        })
        .unwrap();
    phone
        .engine
        .edit_document(&phone.keys, &folder, |doc| {
            let entry = FileEntry {
                size: 1,
                content_hash: [1; 32],
                share_id: Some([2; 16]),
                kept: None,
                modified: 1,
            };
            doc.put_file("2026/trip/notes.txt", &entry)
        })
        .unwrap();
    // Timed from the push, not from the edits above, which are slow in a debug
    // build on a busy CI machine. Well under the 10 s wait, so a server that only
    // answers when the wait runs out still fails.
    let pushed = Instant::now();
    push(&app, &laptop).await;
    let (changes, woke) = waiting.await.unwrap();
    assert!(!changes["docs"].as_array().unwrap().is_empty());
    let after_push = woke.saturating_duration_since(pushed);
    assert!(
        after_push < Duration::from_secs(5),
        "woke {after_push:?} after the push"
    );
    push(&app, &tablet).await;
    push(&app, &phone).await;
    for device in devices {
        pull(&app, device).await;
    }
    let text = laptop.engine.document(&note).unwrap().text().unwrap();
    assert_eq!(text, "Friday: Pack bags and passports");
    let files = laptop.engine.document(&folder).unwrap().files().unwrap();
    assert_eq!(files.len(), 1000);
    for device in devices {
        let doc = device.engine.document(&note).unwrap();
        assert_eq!(doc.text().unwrap(), text);
        assert_eq!(
            device.engine.document(&folder).unwrap().files().unwrap(),
            files
        );
    }
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM sync_ops WHERE doc_id = $1")
        .bind(folder.as_slice())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, 4, "create, import, and two concurrent edits");
    eprintln!(
        "1,000-file folder: edit, sync and merge on 3 devices in {:?}",
        started.elapsed()
    );

    // A fourth device joins. The laptop learns of it and posts snapshots, which
    // compact the history; the new device reads everything from them.
    let mut new_chain = chain.clone();
    add(&mut new_chain, &laptop.keys, &w.1);
    put_chain(&app, &new_chain).await;
    let watch = join(&app, &new_chain, w).await;
    laptop
        .engine
        .set_own_chain(&laptop.keys, &new_chain)
        .unwrap();
    assert!(
        push(&app, &laptop)
            .await
            .iter()
            .all(|s| *s == StatusCode::CREATED)
    );
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM sync_ops WHERE doc_id = $1")
        .bind(folder.as_slice())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, 1, "the snapshot replaced the folder's history");
    pull(&app, &watch).await;
    assert_eq!(watch.engine.document(&note).unwrap().text().unwrap(), text);
    assert_eq!(
        watch.engine.document(&folder).unwrap().files().unwrap(),
        files
    );
    // Devices that already had everything just apply the snapshot again.
    assert!(
        pull(&app, &phone)
            .await
            .iter()
            .all(|o| *o == OpOutcome::Applied)
    );
    assert_eq!(
        phone.engine.document(&folder).unwrap().files().unwrap(),
        files
    );

    // Deleting removes it everywhere, then from the server.
    phone.engine.delete_document(&phone.keys, &note).unwrap();
    push(&app, &phone).await;
    pull(&app, &tablet).await;
    assert!(
        tablet
            .engine
            .documents()
            .unwrap()
            .iter()
            .all(|d| d.doc_id != note)
    );
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/v1/sync/docs/{}", hex(&note)),
        Some(&phone.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn ops_stay_within_the_account() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool));
    let (a, b, s) = (local("a-acct"), local("b-acct"), local("stranger-acct"));
    let mut chain = new_account(&app, &a.1).await;
    add(&mut chain, &a.1, &b.1);
    put_chain(&app, &chain).await;
    let stranger_chain = new_account(&app, &s.1).await;
    let a = join(&app, &chain, a).await;
    let b = join(&app, &chain, b).await;
    let stranger = join(&app, &stranger_chain, s).await;

    let doc = a
        .engine
        .create_document(&a.keys, DocKind::Note, "Private")
        .unwrap();
    let op = a.engine.pending_sync_ops().unwrap().remove(0);
    let uri = format!("/v1/sync/docs/{}/ops", hex(&doc));
    // Not under another device's session, another document, or altered.
    assert_eq!(
        call_bytes(&app, Method::POST, &uri, Some(&b.token), op.item.clone())
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let other = format!("/v1/sync/docs/{}/ops", hex(&[9u8; 16]));
    assert_eq!(
        call_bytes(&app, Method::POST, &other, Some(&a.token), op.item.clone())
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let mut altered: proto::SyncOpItem = proto::decode(&op.item).unwrap();
    altered.header.created_at += 1;
    let altered = proto::encode(&altered).unwrap();
    assert_eq!(
        call_bytes(&app, Method::POST, &uri, Some(&a.token), altered)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call_bytes(&app, Method::POST, &uri, Some(&a.token), vec![0; 3])
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call_bytes(
            &app,
            Method::POST,
            &uri,
            Some(&a.token),
            vec![0; sharely_server::documents::MAX_OP_BYTES + 1]
        )
        .await
        .0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(
        call_bytes(&app, Method::POST, &uri, None, op.item.clone())
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(push(&app, &a).await, vec![StatusCode::CREATED]);

    // A stranger cannot address ops to our devices, and never sees ours.
    let stranger_doc = stranger
        .engine
        .create_document(&stranger.keys, DocKind::Note, "x")
        .unwrap();
    let mut forged: proto::SyncOpItem =
        proto::decode(&stranger.engine.pending_sync_ops().unwrap()[0].item).unwrap();
    sharely_core::envelope::seal_header(
        &mut forged.header,
        &stranger.keys,
        &[b.keys.public()],
        &crypto::random_key(),
    )
    .unwrap();
    let forged_uri = format!("/v1/sync/docs/{}/ops", hex(&stranger_doc));
    assert_eq!(
        call_bytes(
            &app,
            Method::POST,
            &forged_uri,
            Some(&stranger.token),
            proto::encode(&forged).unwrap()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (_, changes) = call(
        &app,
        Method::GET,
        "/v1/sync/changes",
        Some(&stranger.token),
        None,
    )
    .await;
    assert!(changes["docs"].as_array().unwrap().is_empty());
    let (_, page) = call(
        &app,
        Method::GET,
        &format!("{uri}?after=0"),
        Some(&stranger.token),
        None,
    )
    .await;
    assert!(page["ops"].as_array().unwrap().is_empty());
    // Our other device gets it.
    assert_eq!(pull(&app, &b).await, vec![OpOutcome::Applied]);
    assert_eq!(b.engine.documents().unwrap()[0].title, "Private");
}
