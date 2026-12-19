use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use crypto::keys::DevicePublicKeys;
use crypto::{encrypt_chunk, merkle_root};
use sharely_core::envelope::fingerprint;
use sharely_core::{Blocking, LocalDevice, ShareEngine, TrustPolicy, block_on};
use std::path::{Path, PathBuf};
use std::time::Duration;
use transport::{LanAdvertiser, TcpConnection, TcpTransport, discover_lan_peers};
use zeroize::Zeroizing;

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
        /// Receiving device's public key, from `sharely id` on that device. Without
        /// it the first device to answer is trusted and its fingerprint printed.
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        iroh: bool,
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
        /// Sending device's public key. Without it the first sender is trusted.
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        iroh: bool,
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
            iroh,
        } => {
            let trust = trust_policy(to.as_deref())?;
            if iroh {
                #[cfg(feature = "iroh-transport")]
                {
                    let runtime = tokio::runtime::Builder::new_multi_thread()
                        .enable_all()
                        .build()?;
                    runtime.block_on(send_iroh(file, chunk_size, database, peer, trust))?;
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
                println!("sent to peer: chunks={}", prepared.header.chunk_count);
            }
            println!("share_id={}", hex(&prepared.header.id));
            println!(
                "chunks={} index_hashes={}",
                prepared.header.chunk_count,
                prepared.hashes.len()
            );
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
            iroh,
        } => {
            let trust = trust_policy(from.as_deref())?;
            if iroh {
                #[cfg(feature = "iroh-transport")]
                {
                    let runtime = tokio::runtime::Builder::new_multi_thread()
                        .enable_all()
                        .build()?;
                    runtime.block_on(listen_iroh(output, database, trust))?;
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
            println!(
                "received share={} chunks={}",
                hex(&received.header.id),
                received.header.chunk_count
            );
        }
    }
    Ok(())
}

#[cfg(feature = "iroh-transport")]
async fn send_iroh(
    file: PathBuf,
    chunk_size: u32,
    database: PathBuf,
    peer: Option<String>,
    trust: TrustPolicy,
) -> Result<()> {
    let peer = peer.ok_or_else(|| anyhow::anyhow!("--peer is required with --iroh"))?;
    let engine = ShareEngine::open(&database)?;
    let me = identity(&engine)?;
    let prepared = engine.create_file_header(&file, chunk_size, share_id_for(&file), &me)?;
    let transport = transport::IrohTransport::bind().await?;
    let mut connection = transport.connect(&peer).await?;
    let receiver = engine
        .send_file(&mut connection, &file, &prepared, &me, &trust)
        .await?;
    print_peer("sent to", &receiver)?;
    println!("sent to peer: chunks={}", prepared.header.chunk_count);
    println!("share_id={}", hex(&prepared.header.id));
    Ok(())
}

#[cfg(feature = "iroh-transport")]
async fn listen_iroh(output: PathBuf, database: PathBuf, trust: TrustPolicy) -> Result<()> {
    let engine = ShareEngine::open(&database)?;
    let me = identity(&engine)?;
    let transport = transport::IrohTransport::bind().await?;
    println!("endpoint_id={}", transport.endpoint_id());
    println!("fingerprint={}", me.fingerprint());
    let mut connection = transport.accept().await?;
    let received = engine
        .receive_file(&mut connection, &output, &me, &trust)
        .await?;
    print_peer("received from", &received.sender)?;
    println!(
        "received share={} chunks={}",
        hex(&received.header.id),
        received.header.chunk_count
    );
    Ok(())
}

/// The CLI is a development tool with no platform keystore, so its key seed is
/// stored in its own database without sealing. Native apps seal it (ADR 0003).
fn identity(engine: &ShareEngine) -> Result<LocalDevice> {
    let name = std::env::var("HOSTNAME").unwrap_or_else(|_| "sharely-cli".into());
    engine.load_or_create_identity(
        &name,
        |seed| Ok(seed.to_vec()),
        |sealed| Ok(Zeroizing::new(sealed.to_vec())),
    )
}

fn share_id_for(file: &Path) -> [u8; 16] {
    let mut id = [0u8; 16];
    let seed = format!("{}:{:?}", file.display(), std::time::SystemTime::now());
    id.copy_from_slice(&blake3::hash(seed.as_bytes()).as_bytes()[..16]);
    id
}

fn trust_policy(public_key: Option<&str>) -> Result<TrustPolicy> {
    let Some(public_key) = public_key else {
        return Ok(TrustPolicy::FirstUse);
    };
    let bytes = hex_decode(public_key).context("public key must be hex")?;
    anyhow::ensure!(
        bytes.len() == 64,
        "public key must be 64 bytes (128 hex characters), as printed by `sharely id`"
    );
    let mut signing = [0u8; 32];
    let mut encryption = [0u8; 32];
    signing.copy_from_slice(&bytes[..32]);
    encryption.copy_from_slice(&bytes[32..]);
    Ok(TrustPolicy::Known(vec![DevicePublicKeys {
        signing,
        encryption,
    }]))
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
