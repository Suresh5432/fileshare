//! The commands the screens call, by name.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rand::Rng;
use serde_json::{Value, json};
use sharely_ffi::{
    AccountStatus, DocumentKind, SharelyClient, SharelyError, TransferListener, TransferProgress,
};

use crate::args::{Args, hex, unhex};
use crate::{Desktop, Failure, Reply, json as records, lock, text_path};

/// As in the phone apps.
pub(crate) const CHUNK_SIZE: u32 = 1024 * 1024;
const HISTORY: u32 = 500;
/// How long a search for nearby devices listens for answers.
const SEARCH_MS: u32 = 1000;

/// Commands that move a file from start to end. Receives are known by their progress.
pub(crate) const MOVING: &[&str] = &[
    "send_nearby",
    "send_mailbox",
    "send_chat_file",
    "send_internet",
    "create_link",
    "open_link",
    "add_folder_file",
    "save_folder_file",
    "resend_folder_file",
];

pub(crate) fn run(app: &Desktop, command: &str, args: &Value) -> Reply {
    let client = &app.client;
    let args = Args(args);
    if let Some(reply) = crate::social::run(app, command, &args) {
        return reply;
    }
    match command {
        "status" => status(app),
        "set_server" => set_server(app, &args),
        "set_known_only" => {
            let mut settings = app.settings();
            settings.known_only = args.flag("knownOnly")?;
            settings.save()?;
            Ok(settings.to_json())
        }
        "set_downloads" => {
            let folder = PathBuf::from(args.text("folder")?);
            if !folder.is_dir() {
                return Err(Failure::new("That is not a folder."));
            }
            let mut settings = app.settings();
            settings.downloads = folder;
            settings.save()?;
            Ok(settings.to_json())
        }
        "set_background" => {
            let mut settings = app.settings();
            settings.background = args.flag("background")?;
            settings.save()?;
            let (on, reply) = (settings.background, settings.to_json());
            drop(settings);
            if !on {
                app.end_background_wait();
            }
            Ok(reply)
        }
        "set_crash_reports" => {
            let mut settings = app.settings();
            settings.crash_reports = args.flag("crashReports")?;
            settings.save()?;
            // Either way: what was kept under the old choice is not sent under the new.
            crate::crash::discard(&app.data);
            Ok(settings.to_json())
        }
        "news" => {
            let after = args.0["after"].as_u64();
            let wait = std::time::Duration::from_secs(wait(&args)?);
            Ok(app.wait_news(after, wait))
        }
        // What the system may keep from the app on the local network.
        "network_access" => Ok(json!({
            "system": std::env::consts::OS,
            "firewall": crate::firewall::state().map(crate::firewall::Access::name),
        })),
        "directory" => Ok(app.directory(&args.text("id")?)),
        "set_directory" => {
            let directory = args.0["directory"].as_str().map(PathBuf::from);
            app.set_directory(&args.text("id")?, directory)
        }
        "sync_directory" => app.sync_directory(&args.text("id")?),
        "qr" => {
            let code = sharely_ffi::qr_code(args.text("text")?)?;
            Ok(json!({ "size": code.size, "modules": code.modules }))
        }

        // The account and its devices.
        "check_account" => Ok(json!(account_state(client.account_status()?))),
        "dismiss_notice" => done(client.dismiss_account_notice()),
        "create_account" => Ok(records::account(&client.create_account()?)),
        "join_request" => Ok(json!(client.join_request(account_id(&args)?)?)),
        "join_account" => Ok(records::account(&client.join_account(account_id(&args)?)?)),
        "describe_request" => {
            let asked = client.describe_join_request(args.text("request")?.trim().to_owned())?;
            Ok(json!({ "name": asked.name, "fingerprint": asked.fingerprint }))
        }
        "approve_request" => {
            let account = client.approve_device(args.text("request")?.trim().to_owned())?;
            Ok(resend_documents(client, records::account(&account)))
        }
        "refresh_account" => Ok(records::account(&client.refresh_account()?)),
        "revoke_device" => {
            let account = client.revoke_device(args.id("device")?)?;
            Ok(resend_documents(client, records::account(&account)))
        }
        "delete_account" => done(client.delete_account()),
        "usage" => Ok(records::usage(&client.fetch_usage()?)),
        "plan" => {
            let plan = client.fetch_entitlement()?;
            let options = client.purchase_options()?;
            Ok(json!({
                "id": plan.plan_id,
                "validUntil": plan.valid_until,
                "cardCheckout": options.card_checkout,
            }))
        }
        "checkout_url" => Ok(json!(client.checkout_url()?)),
        "billing_url" => Ok(json!(client.billing_portal_url()?)),

        "contacts" => Ok(records::list(client.list_contacts()?, records::contact)),
        "add_contact" => add_contact(client, &args),
        "save_peer" => {
            let name = args.filled("name", "a name")?;
            let device = args.id("device")?;
            // Only the client that made the transfer knows the device.
            let contact = app
                .nearby_client
                .save_peer_as_contact(device.clone(), name.clone(), true)
                .or_else(|_| app.transfer_client.save_peer_as_contact(device, name, true))?;
            Ok(records::contact(&contact))
        }
        "verify_contact" => Ok(records::contact(&client.verify_contact(args.id("id")?)?)),
        "refresh_contact" => Ok(records::contact(&client.refresh_contact(args.id("id")?)?)),
        "rename_contact" => {
            let name = args.filled("name", "a name")?;
            Ok(records::contact(
                &client.rename_contact(args.id("id")?, name)?,
            ))
        }
        "remove_contact" => Ok(json!(client.remove_contact(args.id("id")?)?)),
        "groups" => Ok(records::list(client.list_recipient_groups()?, |group| {
            json!({
                "id": hex(&group.group_id),
                "name": group.name,
                "size": group.contact_ids.len().max(group.device_ids.len()),
            })
        })),
        "create_group" => {
            let contacts = args.0["contacts"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|id| id.as_str().and_then(unhex))
                .collect::<Option<Vec<_>>>()
                .filter(|contacts| !contacts.is_empty())
                .ok_or_else(|| Failure::new("Choose who is in the group."))?;
            client.create_contact_group(args.filled("name", "a name")?, contacts)?;
            Ok(Value::Null)
        }
        "delete_group" => Ok(json!(client.delete_recipient_group(args.id("id")?)?)),

        "peers" => Ok(records::list(
            client.discover_peers(SEARCH_MS)?,
            records::peer,
        )),
        "send_nearby" => send_nearby(&app.transfer_client, &args),
        "receive_nearby" => {
            let known_only = app.settings().known_only;
            let downloads = app.downloads()?;
            let _paused = app.pause_background()?;
            app.transfer_as(&args.text("transfer")?, |watch| {
                let _turn = lock(&app.nearby_turn);
                let (client, device) = (&app.nearby_client, random_id());
                if known_only {
                    client.receive_file_from_known_devices(downloads, device, Some(watch))
                } else {
                    client.receive_file(downloads, device, Some(watch))
                }
            })
        }
        "inbox" => {
            // Files of synced folders arrive in the mailbox too, and open in Folders.
            let mut entries = client.mailbox_inbox()?;
            entries.retain(|entry| entry.folder_title.is_none());
            Ok(records::list(entries, records::waiting))
        }
        "receive_mailbox" => app.receive_mailbox(args.id("share")?, &args.text("transfer")?),
        "send_mailbox" => send_mailbox(&app.transfer_client, &args),
        "internet_devices" => app.internet_devices(),
        "send_internet" => {
            app.send_over_internet(source(&args)?, args.id("device")?, &args.text("transfer")?)
        }
        "requests" => Ok(app.requests()),
        "accept_request" => app.accept_request(&args.id("device")?, &args.text("transfer")?),
        "dismiss_request" => {
            app.dismiss_request(&args.id("device")?);
            Ok(Value::Null)
        }
        "transfer" => Ok(app.transfer(&args.text("transfer")?)),
        "cancel_transfer" => {
            if let Some(transfer) = lock(&app.transfers).get(&args.text("transfer")?) {
                transfer.watch.cancel();
            }
            Ok(Value::Null)
        }
        "history" => Ok(records::list(
            client.transfer_history(HISTORY)?,
            records::record,
        )),
        "clear_history" => done(client.clear_transfer_history()),

        "links" => Ok(records::list(client.list_share_links()?, records::link)),
        "create_link" => {
            let link = app.transfer_client.create_share_link(
                source(&args)?,
                CHUNK_SIZE,
                args.number("days")?,
                args.number("downloads")?,
                app.folder("link-staging")?,
            )?;
            Ok(records::link(&link))
        }
        "open_link" => {
            let url = args.filled("url", "a link")?;
            let opened = app.transfer_client.open_share_link(url, app.downloads()?)?;
            Ok(json!({ "path": opened.path, "fileName": opened.file_name }))
        }
        "delete_link" => done(client.delete_share_link(args.id("id")?)),

        "clipboard" => Ok(json!(client.clipboard_sync_enabled()?)),
        "set_clipboard" => {
            let enabled = args.flag("enabled")?;
            client.set_clipboard_sync(enabled)?;
            if !enabled && app.settings().server_url.is_some() {
                client.clear_server_clipboard()?;
            }
            Ok(json!(enabled))
        }
        "send_clipboard" => {
            let text = args.text("text")?;
            if text.is_empty() {
                return Err(Failure::new("There is no text to send."));
            }
            client.send_clipboard("text/plain".into(), text.into_bytes())?;
            Ok(Value::Null)
        }
        "receive_clipboard" => {
            let clip = client.receive_clipboard(wait(&args)?)?;
            Ok(json!(
                clip.filter(|clip| clip.mime.starts_with("text/"))
                    .map(|clip| String::from_utf8_lossy(&clip.data).into_owned())
            ))
        }

        "notes" => documents(client, DocumentKind::Note),
        "folders" => documents(client, DocumentKind::Folder),
        "create_note" => {
            let id = client.create_note(args.filled("title", "a title")?)?;
            Ok(json!(hex(&id)))
        }
        "create_folder" => {
            let id = client.create_folder(args.filled("title", "a name")?)?;
            Ok(json!(hex(&id)))
        }
        "rename_document" => {
            done(client.rename_document(args.id("id")?, args.filled("title", "a name")?))
        }
        "delete_document" => {
            client.delete_document(args.id("id")?)?;
            // What is on this computer stays; there is nothing to keep it in line with.
            app.set_directory(&args.text("id")?, None)
        }
        "note_text" => Ok(json!(client.note_text(args.id("id")?)?)),
        "save_note" => {
            let (base, text) = (args.text("base")?, args.text("text")?);
            Ok(json!(client.save_note_text(args.id("id")?, base, text)?))
        }
        "sync" => {
            let report = client.sync_documents(wait(&args)?)?;
            Ok(json!({
                "changed": records::list(report.changed_doc_ids, |id| json!(hex(id))),
                "skipped": report.skipped.len(),
            }))
        }
        "folder_files" => Ok(records::list(
            client.folder_files(args.id("id")?)?,
            records::file,
        )),
        "add_folder_file" => {
            let source = source(&args)?;
            let name = Path::new(&source)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .ok_or_else(|| Failure::new("That file has no name."))?;
            let bodies = app.folder("folder-files")?;
            let file = client.add_folder_file(args.id("id")?, source, name, bodies, CHUNK_SIZE)?;
            Ok(records::file(&file))
        }
        "save_folder_file" => save_folder_file(app, &args),
        "resend_folder_file" => {
            let bodies = app.folder("folder-files")?;
            let file = client.resend_folder_file(
                args.id("id")?,
                args.text("file")?,
                bodies,
                CHUNK_SIZE,
            )?;
            Ok(records::file(&file))
        }
        "remove_folder_file" => {
            client.remove_folder_files(args.id("id")?, vec![args.text("file")?])?;
            Ok(Value::Null)
        }
        _ => Err(Failure::new(format!("unknown command {command}"))),
    }
}

fn done(result: Result<(), SharelyError>) -> Reply {
    result?;
    Ok(Value::Null)
}

pub(crate) fn random_id() -> Vec<u8> {
    let mut id = vec![0; 16];
    rand::rng().fill_bytes(&mut id);
    id
}

/// How long to wait for something new; the server allows 20 seconds.
fn wait(args: &Args) -> Result<u64, Failure> {
    Ok(args.number("wait")?.unwrap_or(0).min(20).into())
}

/// The file the user chose to send.
pub(crate) fn source(args: &Args) -> Result<String, Failure> {
    let path = args.text("path")?;
    if !Path::new(&path).is_file() {
        return Err(Failure::new("Choose a file. Folders cannot be sent."));
    }
    Ok(path)
}

fn account_id(args: &Args) -> Result<Vec<u8>, Failure> {
    unhex(args.text("user")?.trim())
        .filter(|id| id.len() == 32)
        .ok_or_else(|| Failure::new("The account ID should be 64 hexadecimal characters."))
}

fn account_state(status: AccountStatus) -> &'static str {
    match status {
        AccountStatus::NoAccount => "none",
        AccountStatus::Active => "active",
        AccountStatus::Deleted => "deleted",
        AccountStatus::Removed => "removed",
    }
}

/// What every screen needs, without asking the server.
fn status(app: &Desktop) -> Reply {
    let device = app.client.device_info();
    Ok(json!({
        "device": {
            "name": device.name,
            "fingerprint": device.fingerprint,
            "key": hex(&device.public_key),
        },
        "account": app.client.own_account()?.as_ref().map(records::account),
        "left": account_state(app.client.left_account_status()?),
        "settings": app.settings().to_json(),
    }))
}

fn set_server(app: &Desktop, args: &Args) -> Reply {
    let url = args.filled("url", "the server's address")?;
    app.connect(&url)?;
    let mut settings = app.settings();
    settings.server_url = Some(url);
    settings.save()?;
    Ok(settings.to_json())
}

/// After the account's devices changed, send its notes and folders to the devices it
/// has now. The change stands even if this cannot be done yet: the next sync does it.
fn resend_documents(client: &SharelyClient, account: Value) -> Value {
    let _ = client.sync_documents(0);
    account
}

/// By the code the other app shows: an account ID or a device's key.
fn add_contact(client: &SharelyClient, args: &Args) -> Reply {
    let name = args.filled("name", "a name")?;
    let code = unhex(args.text("code")?.trim()).unwrap_or_default();
    let verified = args.flag("verified")?;
    let contact = match code.len() {
        32 => client.add_account_contact(name, code, verified)?,
        64 => client.add_contact(name, code, verified)?,
        _ => return Err(Failure::new("That is not an account ID or a device key.")),
    };
    Ok(records::contact(&contact))
}

fn send_nearby(client: &SharelyClient, args: &Args) -> Reply {
    let (path, address, share) = (source(args)?, args.text("address")?, random_id());
    let sent = match args.text("to")?.as_str() {
        "own" => client.send_file_to_own_device(path, CHUNK_SIZE, share, address, None)?,
        "contact" => {
            client.send_file_to_contact(path, CHUNK_SIZE, share, address, args.id("id")?, None)?
        }
        "anyone" => client.send_file(path, CHUNK_SIZE, share, address, None)?,
        _ => return Err(Failure::new("Choose who to send to.")),
    };
    Ok(records::summary(&sent))
}

fn send_mailbox(client: &SharelyClient, args: &Args) -> Reply {
    let path = source(args)?;
    let sent = match args.text("to")?.as_str() {
        "own" => client.send_to_own_devices_via_mailbox(path, CHUNK_SIZE)?,
        "contact" => client.send_to_contact_via_mailbox(path, CHUNK_SIZE, args.id("id")?)?,
        "group" => client.send_to_group_via_mailbox(path, CHUNK_SIZE, args.id("id")?)?,
        _ => return Err(Failure::new("Choose who to send to.")),
    };
    Ok(json!({ "devices": sent.recipient_devices }))
}

fn documents(client: &SharelyClient, kind: DocumentKind) -> Reply {
    let mut found = client.list_documents()?;
    found.retain(|document| document.kind == kind);
    Ok(records::list(
        found,
        |document| json!({ "id": hex(&document.doc_id), "title": document.title }),
    ))
}

/// Copy a synced folder's file to the downloads folder, under a name that is free.
fn save_folder_file(app: &Desktop, args: &Args) -> Reply {
    let file = args.text("file")?;
    let bodies = app.folder("folder-files")?;
    let body = app
        .client
        .fetch_folder_file(args.id("id")?, file.clone(), bodies)?;
    let name = file.rsplit('/').next().unwrap_or_default();
    let name = sharely_core::link::safe_file_name(name);
    let folder = PathBuf::from(app.downloads()?);
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name.as_str(), String::new()),
    };
    for copy in 0..1000 {
        let target = match copy {
            0 => folder.join(&name),
            _ => folder.join(format!("{stem} ({copy}){extension}")),
        };
        // Made here, so a file that appears meanwhile is never overwritten.
        let mut output = match std::fs::File::create_new(&target) {
            Ok(output) => output,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        };
        let copied = std::fs::File::open(&body)
            .and_then(|mut input| std::io::copy(&mut input, &mut output))
            .and_then(|_| output.sync_all());
        if let Err(error) = copied {
            let _ = std::fs::remove_file(&target);
            return Err(error.into());
        }
        return Ok(json!({ "path": text_path(&target), "fileName": name }));
    }
    Err(Failure::new(
        "The downloads folder has too many files with that name.",
    ))
}

/// Keeps a receive's latest progress for the screen to ask for.
pub(crate) struct Progress(pub Arc<Mutex<Option<TransferProgress>>>);

impl TransferListener for Progress {
    fn progress(&self, progress: TransferProgress) {
        *lock(&self.0) = Some(progress);
    }
}

impl Desktop {
    /// How far a receive is, or null before it starts and after it ends.
    fn transfer(&self, key: &str) -> Value {
        let transfers = lock(&self.transfers);
        let progress = transfers.get(key).and_then(|transfer| {
            let progress = lock(&transfer.progress);
            progress.as_ref().map(|progress| {
                json!({
                    "done": progress.bytes_done,
                    "total": progress.total_bytes,
                    "fraction": progress.fraction,
                })
            })
        });
        json!(progress)
    }
}
