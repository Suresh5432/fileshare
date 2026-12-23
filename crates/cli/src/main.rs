use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use crypto::keys::DevicePublicKeys;
use crypto::{encrypt_chunk, merkle_root};
use sharely_core::envelope::fingerprint;
use sharely_core::{
    Blocking, Contact, LocalDevice, ShareEngine, TrustPolicy, Verification, block_on,
};
use std::path::{Path, PathBuf};
use std::time::Duration;
use transport::{LanAdvertiser, TcpConnection, TcpTransport, discover_lan_peers};

#[derive(Debug, Parser)]
#[command(name = "sharely", about = "Cross-device file sharing")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Send {
        file: PathBuf,
        #[arg(long, default_value = "1048576")]
        chunk_size: u32,
        #[arg(long, default_value = "sharely.sqlite")]
        database: PathBuf,
        #[arg(long)]
        peer: Option<String>,
        /// A contact name, or the receiving device's public key from `sharely id` on
        /// that device. Without it the first device to answer is trusted and its
        /// fingerprint printed.
        #[arg(long)]
        to: Option<String>,
        /// After a first-use transfer, save the receiving device as this contact.
        #[arg(long)]
        save_as: Option<String>,
        #[arg(long)]
        iroh: bool,
    },
    /// Manage the devices this device sends to and accepts shares from.
    Contact {
        #[command(subcommand)]
        command: ContactCommand,
        #[arg(long, default_value = "sharely.sqlite", global = true)]
        database: PathBuf,
    },
    /// Show a sent share's delivery state for each recipient.
    Status {
        share_id: String,
        #[arg(long, default_value = "sharely.sqlite")]
        database: PathBuf,
    },
    /// This device's account on a Sharely server.
    Account {
        #[command(subcommand)]
        command: AccountCommand,
        /// For example https://api.example.org. Plain http works only for localhost.
        #[arg(long, global = true)]
        server: Option<String>,
        #[arg(long, default_value = "sharely.sqlite", global = true)]
        database: PathBuf,
    },
    /// Send and receive files through a Sharely server's mailbox, for devices that
    /// are not online at the same time.
    Mailbox {
        #[command(subcommand)]
        command: MailboxCommand,
        #[arg(long, global = true)]
        server: Option<String>,
        #[arg(long, default_value = "sharely.sqlite", global = true)]
        database: PathBuf,
    },
    /// Clipboard sync with the account's other devices.
    Clipboard {
        #[command(subcommand)]
        command: ClipboardCommand,
        #[arg(long, global = true)]
        server: Option<String>,
        #[arg(long, default_value = "sharely.sqlite", global = true)]
        database: PathBuf,
    },
    /// Notes synced across the account's devices.
    Docs {
        #[command(subcommand)]
        command: DocsCommand,
        #[arg(long, global = true)]
        server: Option<String>,
        #[arg(long, default_value = "sharely.sqlite", global = true)]
        database: PathBuf,
    },
    /// Share links: a file anyone with the link can download in a browser.
    Link {
        #[command(subcommand)]
        command: LinkCommand,
        /// Needed for create, list and delete; `open` uses the server in the link.
        #[arg(long, global = true)]
        server: Option<String>,
        #[arg(long, default_value = "sharely.sqlite", global = true)]
        database: PathBuf,
    },
    /// Print this device's id, public key and fingerprint.
    Id {
        #[arg(long, default_value = "sharely.sqlite")]
        database: PathBuf,
    },
    Receive {
        share_id: String,
        #[arg(long, default_value = "sharely.sqlite")]
        database: PathBuf,
    },
    Peers,
    Bench {
        #[arg(long, default_value = "1073741824")]
        bytes: usize,
        #[arg(long, default_value = "1048576")]
        chunk_size: usize,
        #[arg(long, default_value = "0")]
        min_mib_per_sec: f64,
    },
    Listen {
        #[arg(long, default_value = "127.0.0.1:7878")]
        address: String,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value = "sharely.sqlite")]
        database: PathBuf,
        /// A contact name, or the sending device's public key. Without it the first
        /// sender is trusted.
        #[arg(long)]
        from: Option<String>,
        /// After a first-use transfer, save the sending device as this contact.
        #[arg(long)]
        save_as: Option<String>,
        #[arg(long)]
        iroh: bool,
    },
}

#[derive(Debug, Subcommand)]
enum LinkCommand {
    /// Encrypt and upload a file, then print its link. The key is only in the link.
    Create {
        file: PathBuf,
        /// Capped by the plan; defaults to the plan's maximum.
        #[arg(long)]
        expires_days: Option<u32>,
        /// Unlimited until expiry when left out.
        #[arg(long)]
        max_downloads: Option<u32>,
        #[arg(long, default_value = "1048576")]
        chunk_size: u32,
    },
    /// List this account's live links (without their keys).
    List,
    /// Revoke a link and delete its ciphertext.
    Delete { link_id: String },
    /// Download and decrypt a link.
    Open {
        url: String,
        #[arg(long, default_value = ".")]
        output: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum MailboxCommand {
    /// Upload a file for every device of a contact, or for this account's other
    /// devices when `--to` is left out.
    Send {
        file: PathBuf,
        #[arg(long)]
        to: Option<String>,
        #[arg(long, default_value = "1048576")]
        chunk_size: u32,
    },
    /// List shares waiting for this device.
    Inbox,
    /// Download a share, verify it and remove it from the mailbox.
    Receive {
        share_id: String,
        #[arg(long, default_value = ".")]
        output: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum AccountCommand {
    /// Create an account with this device as its first device and register it.
    Create,
    /// Sign in, refresh the device list from the server and print the plan.
    Show,
    /// On a new device: print a request to join the account `user_id`. Carry it
    /// to a device already in the account and run `account approve` there.
    JoinRequest {
        #[arg(long)]
        user_id: String,
    },
    /// On a device in the account: add the device a join request is for.
    Approve {
        request: String,
        /// Skip the fingerprint confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Remove another device from the account (for example a lost phone).
    Revoke { device_id: String },
    /// On the new device, after approval: join the account.
    Join {
        #[arg(long)]
        user_id: String,
    },
    /// Print a card checkout link (Stripe) for the paid plan. Open it in a
    /// browser, then run `account show` to see the new plan.
    Upgrade,
    /// Print the card billing portal link, to change the card or cancel.
    Billing,
}

#[derive(Debug, Subcommand)]
enum ClipboardCommand {
    /// Turn clipboard sync on for this device.
    On,
    /// Turn it off.
    Off,
    /// Send text (or a file's bytes) to the account's other devices.
    Copy {
        text: Option<String>,
        #[arg(long, conflicts_with = "text")]
        file: Option<PathBuf>,
        #[arg(long, default_value = "text/plain")]
        mime: String,
    },
    /// Print the newest item from another device, waiting up to `--wait` seconds.
    Paste {
        #[arg(long, default_value = "0")]
        wait: u64,
        /// Write the bytes here instead of printing them.
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Remove the account's item from the server.
    Clear,
}

#[derive(Debug, Subcommand)]
enum DocsCommand {
    /// List synced documents.
    List,
    /// Create a note; prints its id.
    NewNote { title: String },
    /// Print a note's text.
    Show { doc_id: String },
    /// Replace a note's text.
    Write { doc_id: String, text: String },
    /// Post this device's edits and apply other devices', waiting up to `--wait`
    /// seconds for changes.
    Sync {
        #[arg(long, default_value = "0")]
        wait: u64,
    },
}

#[derive(Debug, Subcommand)]
enum ContactCommand {
    /// Add a device from the public key `sharely id` prints on it.
    Add {
        name: String,
        public_key: String,
        /// You compared the fingerprint with the one shown on that device.
        #[arg(long)]
        verified: bool,
    },
    List,
    /// Record that you compared this contact's fingerprint on both screens.
    Verify {
        contact: String,
    },
    Remove {
        contact: String,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Send {
            file,
            chunk_size,
            database,
            peer,
            to,
            save_as,
            iroh,
        } => {
            let trust = trust_policy(&ShareEngine::open(&database)?, to.as_deref())?;
            if iroh {
                #[cfg(feature = "iroh-transport")]
                {
                    let runtime = tokio::runtime::Builder::new_multi_thread()
                        .enable_all()
                        .build()?;
                    runtime
                        .block_on(send_iroh(file, chunk_size, database, peer, trust, save_as))?;
                    return Ok(());
                }
                #[cfg(not(feature = "iroh-transport"))]
                bail!("Iroh support is disabled; rebuild with --features iroh-transport");
            }
            let engine = ShareEngine::open(&database)?;
            let me = identity(&engine)?;
            let prepared =
                engine.create_file_header(&file, chunk_size, share_id_for(&file), &me)?;
            if let Some(address) = peer.or_else(|| {
                discover_lan_peers(Duration::from_millis(500))
                    .ok()
                    .and_then(|peers| peers.into_iter().next())
                    .map(|peer| peer.address.to_string())
            }) {
                let connection = TcpConnection::connect(address)?;
                let receiver = block_on(engine.send_file(
                    &mut Blocking(connection),
                    &file,
                    &prepared,
                    &me,
                    &trust,
                ))?;
                print_peer("sent to", &receiver)?;
                save_first_use_peer(&engine, &trust, save_as.as_deref(), receiver)?;
                println!("sent to peer: chunks={}", prepared.header.chunk_count);
            }
            println!("share_id={}", hex(&prepared.header.id));
            println!(
                "chunks={} index_hashes={}",
                prepared.header.chunk_count,
                prepared.hashes.len()
            );
        }
        Command::Account {
            command,
            server,
            database,
        } => {
            let server = server.context("--server is required")?;
            let server = sharely_net::ServerClient::new(&server)?;
            let engine = ShareEngine::open(&database)?;
            let me = identity(&engine)?;
            match command {
                AccountCommand::Create => {
                    let chain = match engine.own_chain()? {
                        Some(chain) => chain,
                        None => {
                            let now = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)?
                                .as_secs();
                            let chain = vec![
                                crypto::chain::genesis(&me.keys, &me.name, now)
                                    .map_err(|error| anyhow::anyhow!("{error}"))?,
                            ];
                            // Saved before the upload, so a retry sends the same account.
                            engine.set_own_chain(&me.keys, &chain)?;
                            chain
                        }
                    };
                    match server.create_account(&chain) {
                        Ok(_) => println!("account created"),
                        Err(error) if error.status() == Some(409) => {
                            println!("account already registered")
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
                AccountCommand::Show => {}
                AccountCommand::JoinRequest { user_id } => {
                    let user_id: [u8; 32] = hex_decode(&user_id)?
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("user id must be 64 hex characters"))?;
                    println!("fingerprint={}", fingerprint(&me.keys.public()));
                    println!(
                        "{}",
                        sharely_core::account::join_request(&me.keys, &me.name, &user_id)?
                    );
                    return Ok(());
                }
                AccountCommand::Approve { request, yes } => {
                    let (_, device, _) = sharely_core::account::read_join_request(&request)?;
                    println!(
                        "device={} name={} fingerprint={}",
                        hex(&device.device_id),
                        device.name,
                        sharely_core::account::device_fingerprint(&device)
                    );
                    if !yes {
                        eprint!(
                            "Add this device if the fingerprint matches its screen. Add? [y/N] "
                        );
                        let mut answer = String::new();
                        std::io::stdin().read_line(&mut answer)?;
                        if !answer.trim().eq_ignore_ascii_case("y") {
                            bail!("not approved");
                        }
                    }
                    let user_id = engine
                        .own_devices()?
                        .context("this device has no account")?
                        .user_id;
                    let (latest, _) = server.fetch_chain(&user_id)?;
                    engine.set_own_chain(&me.keys, &latest)?;
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_secs();
                    let (chain, _) = engine.approve_join(&me.keys, &request, now)?;
                    server.update_chain(&user_id, &chain)?;
                    engine.set_own_chain(&me.keys, &chain)?;
                    println!("approved");
                }
                AccountCommand::Revoke { device_id } => {
                    let device_id: [u8; 16] = hex_decode(&device_id)?
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("device id must be 32 hex characters"))?;
                    let user_id = engine
                        .own_devices()?
                        .context("this device has no account")?
                        .user_id;
                    let (latest, _) = server.fetch_chain(&user_id)?;
                    engine.set_own_chain(&me.keys, &latest)?;
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_secs();
                    let chain = engine.revoke_device(&me.keys, &device_id, now)?;
                    server.update_chain(&user_id, &chain)?;
                    engine.set_own_chain(&me.keys, &chain)?;
                    println!("revoked; run `sharely docs sync` to re-send unsent edits");
                }
                AccountCommand::Upgrade => {
                    println!("{}", server.checkout_url(&me.keys)?);
                    return Ok(());
                }
                AccountCommand::Billing => {
                    println!("{}", server.billing_portal_url(&me.keys)?);
                    return Ok(());
                }
                AccountCommand::Join { user_id } => {
                    let user_id: [u8; 32] = hex_decode(&user_id)?
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("user id must be 64 hex characters"))?;
                    let (chain, set) = server.fetch_chain(&user_id)?;
                    if !set.is_active(&me.keys.public().device_id()) {
                        bail!("this device has not been approved yet");
                    }
                    engine.set_own_chain(&me.keys, &chain)?;
                    println!("joined");
                }
            }
            let user_id = engine
                .own_devices()?
                .context("this device has no account; run `sharely account create`")?
                .user_id;
            let (chain, _) = server.fetch_chain(&user_id)?;
            let set = engine.set_own_chain(&me.keys, &chain)?;
            let entitlement = server.entitlement(&me.keys)?;
            engine.save_entitlement(&hex(&user_id), &entitlement)?;
            println!("user_id={}", hex(&user_id));
            for device in set.active.values() {
                println!("device={} name={}", hex(&device.device_id), device.name);
            }
            println!("plan={}", entitlement.plan_id);
        }
        Command::Clipboard {
            command,
            server,
            database,
        } => {
            let engine = ShareEngine::open(&database)?;
            let me = identity(&engine)?;
            match command {
                ClipboardCommand::On => {
                    engine.set_clipboard_sync(true)?;
                    println!("clipboard sync on");
                    return Ok(());
                }
                ClipboardCommand::Off => {
                    engine.set_clipboard_sync(false)?;
                    println!("clipboard sync off");
                    return Ok(());
                }
                _ => {}
            }
            let server = sharely_net::ServerClient::new(&server.context("--server is required")?)?;
            let remote = CliSync {
                server: &server,
                engine: &engine,
                keys: &me.keys,
            };
            match command {
                ClipboardCommand::Copy { text, file, mime } => {
                    let data = match (text, file) {
                        (Some(text), None) => text.into_bytes(),
                        (None, Some(file)) => std::fs::read(file)?,
                        _ => bail!("give text or --file"),
                    };
                    let seq = sharely_core::remote::send_clip(
                        || Ok(&engine),
                        &me.keys,
                        &remote,
                        &mime,
                        &data,
                    )?;
                    println!("sent seq={seq}");
                }
                ClipboardCommand::Paste { wait, output } => {
                    match sharely_core::remote::receive_clip(
                        || Ok(&engine),
                        &me.keys,
                        &remote,
                        wait,
                    )? {
                        None => eprintln!("nothing new"),
                        Some(clip) => match output {
                            Some(path) => {
                                std::fs::write(&path, &*clip.data)?;
                                println!("saved={} mime={}", path.display(), clip.mime);
                            }
                            None if clip.mime.starts_with("text/") => {
                                println!("{}", String::from_utf8_lossy(&clip.data))
                            }
                            None => bail!("{} item; use --output FILE", clip.mime),
                        },
                    }
                }
                ClipboardCommand::Clear => {
                    server.clear_clipboard(&me.keys)?;
                    println!("cleared");
                }
                ClipboardCommand::On | ClipboardCommand::Off => unreachable!("handled above"),
            }
        }
        Command::Docs {
            command,
            server,
            database,
        } => {
            let engine = ShareEngine::open(&database)?;
            let me = identity(&engine)?;
            let doc_id = |text: &str| -> Result<[u8; 16]> {
                hex_decode(text)?
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("document id must be 32 hex characters"))
            };
            match command {
                DocsCommand::List => {
                    for doc in engine.documents()? {
                        println!(
                            "doc_id={} kind={} title={}",
                            hex(&doc.doc_id),
                            doc.kind.map_or("pending", |kind| kind.as_str()),
                            doc.title
                        );
                    }
                }
                DocsCommand::NewNote { title } => {
                    let id = engine.create_document(
                        &me.keys,
                        sharely_core::documents::DocKind::Note,
                        &title,
                    )?;
                    println!("{}", hex(&id));
                }
                DocsCommand::Show { doc_id: id } => {
                    print!("{}", engine.document(&doc_id(&id)?)?.text()?);
                }
                DocsCommand::Write { doc_id: id, text } => {
                    engine.edit_document(&me.keys, &doc_id(&id)?, |doc| doc.set_text(&text))?;
                    println!("saved; run `sharely docs sync` to send it");
                }
                DocsCommand::Sync { wait } => {
                    let server =
                        sharely_net::ServerClient::new(&server.context("--server is required")?)?;
                    let remote = CliSync {
                        server: &server,
                        engine: &engine,
                        keys: &me.keys,
                    };
                    let report = sharely_core::remote::sync_documents(
                        || Ok(&engine),
                        &me.keys,
                        &remote,
                        wait,
                    )?;
                    println!("posted={} applied={}", report.posted, report.applied);
                    for id in report.changed {
                        println!("changed={}", hex(&id));
                    }
                    for (id, reason) in report.skipped {
                        println!("skipped={} reason={reason}", hex(&id));
                    }
                }
            }
        }
        Command::Link {
            command: LinkCommand::Open { url, output },
            ..
        } => {
            let link = sharely_core::link::parse_link_url(&url)?;
            let origin = url
                .split_once('#')
                .map_or(url.as_str(), |(before, _)| before)
                .rsplit_once("/l/")
                .map(|(origin, _)| origin)
                .context("not a share link")?;
            let server = sharely_net::ServerClient::new(origin)?;
            let layout = server.public_link(&link.link_id)?;
            std::fs::create_dir_all(&output)?;
            let partial = output.join(format!(".{}.part", hex(&link.link_id)));
            let size = sharely_core::link::download_link(
                &link,
                layout.cipher,
                layout.chunk_size,
                layout.chunk_count,
                &partial,
                |index| Ok(server.public_link_chunk(&link.link_id, index)?),
            )
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&partial);
            })?;
            let path = sharely_core::link::unused_path(
                &output,
                &sharely_core::link::safe_file_name(&link.file_name),
            );
            std::fs::rename(&partial, &path)?;
            println!("saved={} bytes={size}", path.display());
        }
        Command::Link {
            command,
            server,
            database,
        } => {
            let server = server.context("--server is required")?;
            let server = sharely_net::ServerClient::new(&server)?;
            let engine = ShareEngine::open(&database)?;
            let me = identity(&engine)?;
            let keys = &me.keys;
            match command {
                LinkCommand::Create {
                    file,
                    expires_days,
                    max_downloads,
                    chunk_size,
                } => {
                    let reserved = std::cell::Cell::new(None);
                    let work = std::env::temp_dir()
                        .join(format!("sharely-link-{}", hex(&crypto::random_key()[..8])));
                    let result = sharely_core::link::upload_link(
                        &file,
                        chunk_size,
                        &work,
                        |chunk_count, size_bytes| {
                            let link = server.create_link(
                                keys,
                                &sharely_net::LinkRequest {
                                    size_bytes,
                                    chunk_size,
                                    chunk_count,
                                    cipher: sharely_core::link::LINK_CIPHER.id(),
                                    expires_days,
                                    max_downloads,
                                },
                            )?;
                            reserved.set(Some(link.link_id));
                            Ok(link.link_id)
                        },
                        |link_id, index, ciphertext| {
                            Ok(server.upload_link_chunk(keys, link_id, index, ciphertext)?)
                        },
                        |link_id| {
                            server.complete_link(keys, link_id)?;
                            Ok(())
                        },
                    );
                    let uploaded = result.inspect_err(|_| {
                        if let Some(link_id) = reserved.get() {
                            let _ = server.delete_link(keys, &link_id);
                        }
                    })?;
                    println!(
                        "{}",
                        sharely_core::link::link_url(
                            server.base_url(),
                            &uploaded.link_id,
                            &uploaded.key,
                            &uploaded.file_name,
                        )
                    );
                }
                LinkCommand::List => {
                    for link in server.list_links(keys)? {
                        println!(
                            "link_id={} bytes={} downloads={}/{} expires={} complete={}",
                            hex(&link.link_id),
                            link.size_bytes,
                            link.download_count,
                            link.max_downloads
                                .map_or_else(|| "unlimited".into(), |max| max.to_string()),
                            link.expires_at,
                            link.completed
                        );
                    }
                }
                LinkCommand::Delete { link_id } => {
                    let link_id: [u8; 16] = hex_decode(&link_id)?
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("link id must be 32 hex characters"))?;
                    server.delete_link(keys, &link_id)?;
                    println!("deleted");
                }
                LinkCommand::Open { .. } => unreachable!("handled above"),
            }
        }
        Command::Mailbox {
            command,
            server,
            database,
        } => {
            let server = server.context("--server is required")?;
            let server = sharely_net::ServerClient::new(&server)?;
            let engine = ShareEngine::open(&database)?;
            let me = identity(&engine)?;
            let keys = &me.keys;
            match command {
                MailboxCommand::Send {
                    file,
                    to,
                    chunk_size,
                } => {
                    let recipients = match to {
                        Some(name) => {
                            engine.contact_recipients(&find_contact(&engine, &name)?.id)?
                        }
                        None => engine.own_other_devices(&me)?,
                    };
                    anyhow::ensure!(!recipients.is_empty(), "no devices to send to");
                    let share_id: [u8; 16] = crypto::random_key()[..16].try_into()?;
                    let created = std::cell::Cell::new(false);
                    let result = engine.send_via_mailbox(
                        &file,
                        chunk_size,
                        share_id,
                        &me,
                        &recipients,
                        |header, size| {
                            server.create_mailbox_share(keys, header, size)?;
                            created.set(true);
                            Ok(())
                        },
                        |index, ciphertext| {
                            Ok(server.upload_mailbox_chunk(keys, &share_id, index, ciphertext)?)
                        },
                        || Ok(server.complete_mailbox_share(keys, &share_id)?),
                    );
                    match result {
                        Ok(share) => println!(
                            "share_id={} chunks={} bytes={} devices={}",
                            hex(&share_id),
                            share.header.chunk_count,
                            share.size_bytes,
                            recipients.len()
                        ),
                        Err(error) => {
                            if created.get() {
                                let _ = server.delete_mailbox_share(keys, &share_id);
                            }
                            return Err(error);
                        }
                    }
                }
                MailboxCommand::Inbox => {
                    for entry in server.mailbox_inbox(keys)? {
                        let sender = engine
                            .known_device(&entry.sender_device)?
                            .map_or_else(|| "unknown device".into(), |device| device.name);
                        println!(
                            "share_id={} from={} sender_device={} bytes={} chunks={}",
                            hex(&entry.share_id),
                            sender,
                            hex(&entry.sender_device),
                            entry.size_bytes,
                            entry.chunk_count
                        );
                    }
                }
                MailboxCommand::Receive { share_id, output } => {
                    let share_id: [u8; 16] = hex_decode(&share_id)?
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("share id must be 32 hex characters"))?;
                    let header = server.mailbox_header(keys, &share_id)?;
                    std::fs::create_dir_all(&output)?;
                    let path = output.join(format!("share-{}", hex(&share_id)));
                    let received = engine.receive_via_mailbox(&header, &path, &me, |index| {
                        Ok(server.download_mailbox_chunk(keys, &share_id, index)?)
                    })?;
                    server.mark_mailbox_downloaded(keys, &share_id)?;
                    let saved =
                        sharely_core::place_received_file(&path, received.manifest.as_ref())?;
                    println!(
                        "saved={} type={} from={}",
                        saved.display(),
                        received
                            .manifest
                            .as_ref()
                            .map_or("application/octet-stream", |manifest| manifest
                                .media_type
                                .as_str()),
                        received.sender.name
                    );
                }
            }
        }
        Command::Id { database } => {
            let engine = ShareEngine::open(&database)?;
            let me = identity(&engine)?;
            let public = me.keys.public();
            println!("device_id={}", hex(&public.device_id()));
            println!(
                "public_key={}{}",
                hex(&public.signing),
                hex(&public.encryption)
            );
            println!("fingerprint={}", me.fingerprint());
        }
        Command::Receive { share_id, database } => {
            let bytes = hex_decode(&share_id)?;
            let mut id = [0u8; 16];
            id.copy_from_slice(&bytes[..16]);
            let engine = ShareEngine::open(database)?;
            let bitmap = engine.resume_bitmap(&id)?;
            println!(
                "share_id={} missing_ranges={:?}",
                share_id,
                bitmap.missing_ranges(0)
            );
        }
        Command::Peers => {
            let peers = discover_lan_peers(Duration::from_millis(750))?;
            if peers.is_empty() {
                println!("No peers discovered");
            } else {
                for peer in peers {
                    println!("device={} address={}", hex(&peer.device_id), peer.address);
                }
            }
        }
        Command::Bench {
            bytes,
            chunk_size,
            min_mib_per_sec,
        } => {
            anyhow::ensure!(bytes > 0, "bytes must be greater than zero");
            anyhow::ensure!(
                chunk_size > 0 && chunk_size <= 16 * 1024 * 1024 - 64,
                "invalid benchmark chunk size"
            );
            let start = std::time::Instant::now();
            let key = [7u8; 32];
            let share_id = [3u8; 16];
            let mut hashes = Vec::new();
            let mut processed = 0usize;
            while processed < bytes {
                let len = (bytes - processed).min(chunk_size);
                let chunk = vec![0u8; len];
                let index = (processed / chunk_size) as u32;
                let is_last = processed + len == bytes;
                let (ciphertext, chunk_hash) =
                    encrypt_chunk(&key, &share_id, index, is_last, &chunk)
                        .map_err(anyhow::Error::msg)?;
                anyhow::ensure!(
                    !ciphertext.is_empty(),
                    "benchmark produced empty ciphertext"
                );
                hashes.push(chunk_hash);
                processed += len;
            }
            let elapsed = start.elapsed();
            let mib = bytes as f64 / (1024.0 * 1024.0);
            let mib_per_sec = mib / elapsed.as_secs_f64().max(f64::EPSILON);
            if mib_per_sec < min_mib_per_sec {
                bail!("benchmark below gate: {mib_per_sec:.2} MiB/s < {min_mib_per_sec:.2} MiB/s");
            }
            println!(
                "bytes={} chunks={} hash={} elapsed={:?} throughput_mib_per_sec={:.2}",
                bytes,
                hashes.len(),
                hex(&merkle_root(&hashes)),
                elapsed,
                mib_per_sec
            );
        }
        Command::Listen {
            address,
            output,
            database,
            from,
            save_as,
            iroh,
        } => {
            let trust = trust_policy(&ShareEngine::open(&database)?, from.as_deref())?;
            if iroh {
                #[cfg(feature = "iroh-transport")]
                {
                    let runtime = tokio::runtime::Builder::new_multi_thread()
                        .enable_all()
                        .build()?;
                    runtime.block_on(listen_iroh(output, database, trust, save_as))?;
                    return Ok(());
                }
                #[cfg(not(feature = "iroh-transport"))]
                bail!("Iroh support is disabled; rebuild with --features iroh-transport");
            }
            let engine = ShareEngine::open(&database)?;
            let me = identity(&engine)?;
            let server = TcpTransport::listen(address.as_str())?;
            let local_address = server.local_addr()?;
            let device_id = me.keys.public().device_id();
            let _advertiser = LanAdvertiser::start(device_id, local_address.port())?;
            println!("listening on {local_address}");
            println!("device_id={}", hex(&device_id));
            println!("fingerprint={}", me.fingerprint());
            let connection = server.accept()?;
            let received =
                block_on(engine.receive_file(&mut Blocking(connection), &output, &me, &trust))?;
            print_peer("received from", &received.sender)?;
            save_first_use_peer(&engine, &trust, save_as.as_deref(), received.sender.clone())?;
            println!(
                "received share={} chunks={}",
                hex(&received.header.id),
                received.header.chunk_count
            );
        }
        Command::Contact { command, database } => {
            let engine = ShareEngine::open(&database)?;
            match command {
                ContactCommand::Add {
                    name,
                    public_key,
                    verified,
                } => {
                    let keys = parse_public_key(&public_key)?;
                    let record = proto::DeviceRecord {
                        device_id: keys.device_id(),
                        signing_public: keys.signing,
                        encryption_public: keys.encryption,
                        name: name.clone(),
                    };
                    let verification = if verified {
                        Verification::Fingerprint
                    } else {
                        Verification::FirstUse
                    };
                    let contact = engine.add_device_contact(&name, record, verification)?;
                    print_contact(&contact)?;
                }
                ContactCommand::List => {
                    for contact in engine.contacts()? {
                        print_contact(&contact)?;
                    }
                }
                ContactCommand::Verify { contact } => {
                    let id = find_contact(&engine, &contact)?.id;
                    print_contact(&engine.mark_contact_verified(&id, Verification::Fingerprint)?)?;
                }
                ContactCommand::Remove { contact } => {
                    let contact = find_contact(&engine, &contact)?;
                    engine.remove_contact(&contact.id)?;
                    println!("removed {}", contact.name);
                }
            }
        }
        Command::Status { share_id, database } => {
            let engine = ShareEngine::open(&database)?;
            let share_id: [u8; 16] = hex_decode(&share_id)?
                .try_into()
                .map_err(|_| anyhow::anyhow!("share id must be 16 bytes"))?;
            let statuses = engine.recipient_statuses(&share_id)?;
            if statuses.is_empty() {
                println!("no recipients recorded for this share");
            }
            for view in statuses {
                let who = view
                    .contact
                    .as_ref()
                    .map_or_else(|| "(not a contact)".to_owned(), |c| c.name.clone());
                println!(
                    "{} device={} state={} updated_at={}{}",
                    who,
                    hex(&view.status.recipient),
                    view.status.state.as_str(),
                    view.status.updated_at,
                    view.status
                        .reason
                        .as_deref()
                        .map(|reason| format!(" reason={reason:?}"))
                        .unwrap_or_default()
                );
            }
        }
    }
    Ok(())
}

fn print_contact(contact: &Contact) -> Result<()> {
    println!(
        "{} id={} verification={}",
        contact.name,
        hex(&contact.id),
        contact.verification.as_str()
    );
    for device in &contact.devices {
        let keys = sharely_core::envelope::public_keys(&device.record)?;
        println!(
            "  device={} name={:?} fingerprint={}{}",
            hex(&device.record.device_id),
            device.record.name,
            fingerprint(&keys),
            if device.revoked { " revoked" } else { "" }
        );
    }
    Ok(())
}

/// Find a contact by exact id (hex) or by name, ignoring case.
fn find_contact(engine: &ShareEngine, query: &str) -> Result<Contact> {
    let contacts = engine.contacts()?;
    if let Some(contact) = contacts.iter().find(|c| hex(&c.id) == query) {
        return Ok(contact.clone());
    }
    let mut matches = contacts
        .into_iter()
        .filter(|c| c.name.eq_ignore_ascii_case(query));
    match (matches.next(), matches.next()) {
        (Some(contact), None) => Ok(contact),
        (Some(_), Some(_)) => bail!("several contacts are named {query:?}; use the id"),
        (None, _) => bail!("no contact named {query:?}"),
    }
}

/// Pin a peer the user accepted on first use, so later transfers can require it.
fn save_first_use_peer(
    engine: &ShareEngine,
    trust: &TrustPolicy,
    name: Option<&str>,
    peer: proto::DeviceRecord,
) -> Result<()> {
    let Some(name) = name else { return Ok(()) };
    anyhow::ensure!(
        matches!(trust, TrustPolicy::FirstUse)
            || engine.contact_for_device(&peer.device_id)?.is_none(),
        "--save-as is for first-use transfers"
    );
    let contact = engine.add_device_contact(name, peer, Verification::FirstUse)?;
    println!(
        "saved contact {} (compare the fingerprint, then run `sharely contact verify`)",
        contact.name
    );
    Ok(())
}

#[cfg(feature = "iroh-transport")]
async fn send_iroh(
    file: PathBuf,
    chunk_size: u32,
    database: PathBuf,
    peer: Option<String>,
    trust: TrustPolicy,
    save_as: Option<String>,
) -> Result<()> {
    let peer = peer.ok_or_else(|| anyhow::anyhow!("--peer is required with --iroh"))?;
    let engine = ShareEngine::open(&database)?;
    let me = identity(&engine)?;
    let prepared = engine.create_file_header(&file, chunk_size, share_id_for(&file), &me)?;
    let transport = transport::IrohTransport::bind(&me.keys.transport_secret()).await?;
    let mut connection = transport.connect(&peer).await?;
    let receiver = engine
        .send_file(&mut connection, &file, &prepared, &me, &trust)
        .await?;
    print_peer("sent to", &receiver)?;
    save_first_use_peer(&engine, &trust, save_as.as_deref(), receiver)?;
    println!("sent to peer: chunks={}", prepared.header.chunk_count);
    println!("share_id={}", hex(&prepared.header.id));
    Ok(())
}

#[cfg(feature = "iroh-transport")]
async fn listen_iroh(
    output: PathBuf,
    database: PathBuf,
    trust: TrustPolicy,
    save_as: Option<String>,
) -> Result<()> {
    let engine = ShareEngine::open(&database)?;
    let me = identity(&engine)?;
    let transport = transport::IrohTransport::bind(&me.keys.transport_secret()).await?;
    println!("endpoint_id={}", transport.endpoint_id());
    println!("fingerprint={}", me.fingerprint());
    let mut connection = transport.accept().await?;
    let received = engine
        .receive_file(&mut connection, &output, &me, &trust)
        .await;
    // The receipt is this side's last message; let the sender read it and hang up
    // before the endpoint is dropped.
    connection
        .wait_closed(std::time::Duration::from_secs(5))
        .await;
    let received = received?;
    print_peer("received from", &received.sender)?;
    save_first_use_peer(&engine, &trust, save_as.as_deref(), received.sender.clone())?;
    println!(
        "received share={} chunks={}",
        hex(&received.header.id),
        received.header.chunk_count
    );
    Ok(())
}

/// The CLI is a development tool with no platform keystore, so its key seed is
/// stored in its own database without sealing. Native apps seal it (ADR 0003).
/// `SyncServer` over the HTTP client.
struct CliSync<'a> {
    server: &'a sharely_net::ServerClient,
    engine: &'a ShareEngine,
    keys: &'a crypto::keys::DeviceKeys,
}

impl sharely_core::remote::SyncServer for CliSync<'_> {
    fn post_clip(&self, item: &[u8]) -> Result<u64> {
        Ok(self.server.post_clipboard(self.keys, item)?)
    }

    fn poll_clip(&self, after: u64, wait: u64) -> Result<Option<(u64, Vec<u8>)>> {
        Ok(self.server.poll_clipboard(self.keys, after, wait)?)
    }

    fn post_op(&self, doc_id: &[u8; 16], item: &[u8], through: Option<u64>) -> Result<u64> {
        Ok(self.server.post_sync_op(self.keys, doc_id, item, through)?)
    }

    fn changes(&self, after: u64, wait: u64) -> Result<(Vec<[u8; 16]>, u64)> {
        Ok(self.server.sync_changes(self.keys, after, wait)?)
    }

    fn ops(&self, doc_id: &[u8; 16], after: u64) -> Result<sharely_core::remote::OpPage> {
        Ok(self.server.sync_ops(self.keys, doc_id, after)?)
    }

    fn refresh_chain(&self) -> Result<()> {
        let user_id = self
            .engine
            .own_devices()?
            .context("this device has no account")?
            .user_id;
        let (chain, _) = self.server.fetch_chain(&user_id)?;
        self.engine.set_own_chain(self.keys, &chain)?;
        Ok(())
    }

    fn is_refusal(&self, error: &anyhow::Error) -> bool {
        error
            .downcast_ref::<sharely_net::NetError>()
            .and_then(sharely_net::NetError::status)
            == Some(403)
    }
}

fn identity(engine: &ShareEngine) -> Result<LocalDevice> {
    let name = std::env::var("HOSTNAME").unwrap_or_else(|_| "sharely-cli".into());
    open_identity(engine, &name)
}

/// Windows protects the key for its user.
#[cfg(windows)]
fn open_identity(engine: &ShareEngine, name: &str) -> Result<LocalDevice> {
    engine.load_or_create_sealed_identity(name, keystore::dpapi::seal, keystore::dpapi::unseal)
}

/// The CLI has no key store here, so its database holds the seed as it is.
#[cfg(not(windows))]
fn open_identity(engine: &ShareEngine, name: &str) -> Result<LocalDevice> {
    engine.load_or_create_identity(
        name,
        |seed| Ok(seed.to_vec()),
        |sealed| Ok(zeroize::Zeroizing::new(sealed.to_vec())),
    )
}

fn share_id_for(file: &Path) -> [u8; 16] {
    let mut id = [0u8; 16];
    let seed = format!("{}:{:?}", file.display(), std::time::SystemTime::now());
    id.copy_from_slice(&blake3::hash(seed.as_bytes()).as_bytes()[..16]);
    id
}

/// `--to` / `--from`: a 128-hex-character public key, or a contact name or id.
fn trust_policy(engine: &ShareEngine, peer: Option<&str>) -> Result<TrustPolicy> {
    let Some(peer) = peer else {
        return Ok(TrustPolicy::FirstUse);
    };
    if peer.len() == 128 && peer.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(TrustPolicy::Known(vec![parse_public_key(peer)?]));
    }
    engine.trust_for_contact(&find_contact(engine, peer)?.id)
}

fn parse_public_key(public_key: &str) -> Result<DevicePublicKeys> {
    let bytes = hex_decode(public_key).context("public key must be hex")?;
    anyhow::ensure!(
        bytes.len() == 64,
        "public key must be 64 bytes (128 hex characters), as printed by `sharely id`"
    );
    let mut signing = [0u8; 32];
    let mut encryption = [0u8; 32];
    signing.copy_from_slice(&bytes[..32]);
    encryption.copy_from_slice(&bytes[32..]);
    Ok(DevicePublicKeys {
        signing,
        encryption,
    })
}

fn print_peer(label: &str, device: &proto::DeviceRecord) -> Result<()> {
    let keys = sharely_core::envelope::public_keys(device)?;
    println!(
        "{label}: device={} name={:?} fingerprint={}",
        hex(&device.device_id),
        device.name,
        fingerprint(&keys)
    );
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex_decode(value: &str) -> Result<Vec<u8>> {
    if !value.len().is_multiple_of(2) {
        bail!("value must contain an even number of hex characters");
    }
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).map_err(Into::into))
        .collect()
}
