use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use crypto::{decrypt_chunk, encrypt_chunk, merkle_root};
use proto::{ChunkIndex, RecipientKey, WireMessage};
use sharely_core::ShareEngine;
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::Duration;
use transport::{Connection, LanAdvertiser, TcpConnection, TcpTransport, discover_lan_peers};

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
        #[arg(long)]
        iroh: bool,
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
            iroh,
        } => {
            if iroh {
                #[cfg(feature = "iroh-transport")]
                {
                    let runtime = tokio::runtime::Builder::new_multi_thread()
                        .enable_all()
                        .build()?;
                    runtime.block_on(send_iroh(file, chunk_size, database, peer))?;
                    return Ok(());
                }
                #[cfg(not(feature = "iroh-transport"))]
                bail!("Iroh support is disabled; rebuild with --features iroh-transport");
            }
            let engine = ShareEngine::open(database)?;
            let mut id = [0u8; 16];
            id.copy_from_slice(&blake3::hash(file.to_string_lossy().as_bytes()).as_bytes()[..16]);
            let (mut header, hashes, key) = engine.create_file_header(&file, chunk_size, id)?;
            if let Some(address) = peer.or_else(|| {
                discover_lan_peers(Duration::from_millis(500))
                    .ok()
                    .and_then(|peers| peers.into_iter().next())
                    .map(|peer| peer.address.to_string())
            }) {
                header.recipients = vec![RecipientKey {
                    device_id: [0u8; 16],
                    wrapped_key: key.to_vec(),
                }];
                let mut connection = TcpConnection::connect(address)?;
                connection.send(&WireMessage::Offer {
                    header: header.clone(),
                })?;
                let have = match connection.receive()? {
                    Some(WireMessage::Accept { share_id, have }) if share_id == header.id => have,
                    message => bail!("expected Accept, received {message:?}"),
                };
                let ranges = have.missing_ranges(header.chunk_count);
                connection.send(&WireMessage::Want {
                    share_id: header.id,
                    ranges: ranges.clone(),
                })?;

                let data = std::fs::read(&file)?;
                for (start, end) in ranges {
                    for index in start..end {
                        let start = index as usize * chunk_size as usize;
                        let end = (start + chunk_size as usize).min(data.len());
                        let chunk = &data[start..end];
                        let is_last = index + 1 == header.chunk_count;
                        let (ciphertext, actual_hash) =
                            encrypt_chunk(&key, &header.id, index, is_last, chunk)
                                .map_err(anyhow::Error::msg)?;
                        if actual_hash != hashes[index as usize] {
                            bail!("source changed while preparing share");
                        }
                        connection.send(&WireMessage::ChunkData {
                            share_id: header.id,
                            index,
                            ciphertext,
                        })?;
                    }
                }
                connection.send(&WireMessage::Index {
                    index: ChunkIndex {
                        share_id: header.id,
                        chunk_hashes: hashes.clone(),
                        root_hash: merkle_root(&hashes),
                        signature: Vec::new(),
                    },
                })?;
                match connection.receive()? {
                    Some(WireMessage::Receipt { share_id, .. }) if share_id == header.id => {}
                    message => bail!("expected Receipt, received {message:?}"),
                }
                println!("sent to peer: chunks={}", header.chunk_count);
            }
            println!("share_id={}", hex(&header.id));
            println!(
                "chunks={} index_hashes={}",
                header.chunk_count,
                hashes.len()
            );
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
            iroh,
        } => {
            if iroh {
                #[cfg(feature = "iroh-transport")]
                {
                    let runtime = tokio::runtime::Builder::new_multi_thread()
                        .enable_all()
                        .build()?;
                    runtime.block_on(listen_iroh(output, database))?;
                    return Ok(());
                }
                #[cfg(not(feature = "iroh-transport"))]
                bail!("Iroh support is disabled; rebuild with --features iroh-transport");
            }
            let server = TcpTransport::listen(address.as_str())?;
            let local_address = server.local_addr()?;
            let hash = blake3::hash(address.as_bytes());
            let mut device_id = [0u8; 16];
            device_id.copy_from_slice(&hash.as_bytes()[..16]);
            let _advertiser = LanAdvertiser::start(device_id, local_address.port())?;
            println!("listening on {local_address}");
            println!("device_id={}", hex(&device_id));
            let mut connection = server.accept()?;
            let header = match connection.receive()? {
                Some(WireMessage::Offer { header }) => header,
                message => bail!("expected Offer, received {message:?}"),
            };
            let wrapped_key = header
                .recipients
                .first()
                .map(|recipient| recipient.wrapped_key.as_slice())
                .ok_or_else(|| anyhow::anyhow!("share has no recipient key"))?;
            if wrapped_key.len() != 32 {
                bail!("invalid content key length");
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(wrapped_key);

            let engine = ShareEngine::open(database)?;
            engine.save_received_header(&header, wrapped_key, output.to_string_lossy().as_ref())?;
            let bitmap = engine.resume_bitmap_for(&header.id, header.chunk_count)?;
            connection.send(&WireMessage::Accept {
                share_id: header.id,
                have: bitmap,
            })?;

            match connection.receive()? {
                Some(WireMessage::Want { share_id, ranges }) if share_id == header.id => {
                    if ranges.is_empty() {
                        println!("receiver already has all chunks");
                    }
                }
                message => bail!("expected Want, received {message:?}"),
            }

            let mut output_file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(output)?;
            let mut received = 0u32;
            loop {
                match connection.receive()? {
                    Some(WireMessage::ChunkData {
                        share_id,
                        index,
                        ciphertext,
                    }) if share_id == header.id => {
                        let is_last = index + 1 == header.chunk_count;
                        let plaintext =
                            decrypt_chunk(&key, &header.id, index, is_last, &ciphertext)
                                .map_err(anyhow::Error::msg)?;
                        output_file
                            .seek(SeekFrom::Start(index as u64 * header.chunk_size as u64))?;
                        output_file.write_all(&plaintext)?;
                        received += 1;
                        engine.mark_chunk_received(&header.id, index, header.chunk_count)?;
                    }
                    Some(WireMessage::Index { index }) => {
                        if index.chunk_hashes.len() != header.chunk_count as usize {
                            bail!("chunk index count mismatch");
                        }
                        if merkle_root(&index.chunk_hashes) != index.root_hash {
                            bail!("chunk index root mismatch");
                        }
                        connection.send(&WireMessage::Receipt {
                            share_id: header.id,
                            signed: Vec::new(),
                        })?;
                        break;
                    }
                    Some(message) => bail!("unexpected message: {message:?}"),
                    None => bail!("connection closed before transfer completed"),
                }
            }
            output_file.flush()?;
            println!("received {received} chunks");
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
) -> Result<()> {
    let peer = peer.ok_or_else(|| anyhow::anyhow!("--peer is required with --iroh"))?;
    let engine = ShareEngine::open(database)?;
    let mut id = [0u8; 16];
    id.copy_from_slice(&blake3::hash(file.to_string_lossy().as_bytes()).as_bytes()[..16]);
    let (mut header, hashes, key) = engine.create_file_header(&file, chunk_size, id)?;
    header.recipients = vec![RecipientKey {
        device_id: [0u8; 16],
        wrapped_key: key.to_vec(),
    }];

    let transport = transport::IrohTransport::bind().await?;
    let mut connection = transport.connect(&peer).await?;
    engine
        .send_file(&mut connection, &file, &header, &hashes, &key)
        .await?;
    println!("sent to peer: chunks={}", header.chunk_count);
    println!("share_id={}", hex(&header.id));
    println!(
        "chunks={} index_hashes={}",
        header.chunk_count,
        hashes.len()
    );
    Ok(())
}

#[cfg(feature = "iroh-transport")]
async fn listen_iroh(output: PathBuf, database: PathBuf) -> Result<()> {
    let transport = transport::IrohTransport::bind().await?;
    println!("endpoint_id={}", transport.endpoint_id());
    let mut connection = transport.accept().await?;
    let engine = ShareEngine::open(database)?;
    let header = engine
        .receive_file_with_key_resolver(&mut connection, &output, |header| {
            let wrapped_key = header
                .recipients
                .first()
                .map(|recipient| recipient.wrapped_key.as_slice())
                .ok_or_else(|| anyhow::anyhow!("share has no recipient key"))?;
            if wrapped_key.len() != 32 {
                bail!("invalid content key length");
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(wrapped_key);
            Ok(key)
        })
        .await?;
    println!(
        "received share={} chunks={}",
        hex(&header.id),
        header.chunk_count
    );
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex_decode(value: &str) -> Result<Vec<u8>> {
    if !value.len().is_multiple_of(2) {
        bail!("share id must contain an even number of hex characters");
    }
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).map_err(Into::into))
        .collect()
}
