use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use crypto::{decrypt_chunk, encrypt_chunk, merkle_root};
use proto::{Bitmap, ChunkIndex, RecipientKey, WireMessage};
use sharely_core::ShareEngine;
use std::io::Write;
use std::path::PathBuf;
use transport::{Connection, TcpConnection, TcpTransport};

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
    },
    Listen {
        #[arg(long, default_value = "127.0.0.1:7878")]
        address: String,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value = "sharely.sqlite")]
        database: PathBuf,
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
        } => {
            let engine = ShareEngine::open(database)?;
            let mut id = [0u8; 16];
            id.copy_from_slice(&blake3::hash(file.to_string_lossy().as_bytes()).as_bytes()[..16]);
            let (mut header, hashes, key) = engine.create_file_header(&file, chunk_size, id)?;
            if let Some(address) = peer {
                header.recipients = vec![RecipientKey {
                    device_id: [0u8; 16],
                    wrapped_key: key.to_vec(),
                }];
                let mut connection = TcpConnection::connect(address)?;
                connection.send(&WireMessage::Offer {
                    header: header.clone(),
                })?;
                match connection.receive()? {
                    Some(WireMessage::Accept { share_id, .. }) if share_id == header.id => {}
                    message => bail!("expected Accept, received {message:?}"),
                }

                let data = std::fs::read(&file)?;
                for (index, chunk) in data.chunks(chunk_size as usize).enumerate() {
                    let is_last = index + 1 == header.chunk_count as usize;
                    let (ciphertext, actual_hash) =
                        encrypt_chunk(&key, &header.id, index as u32, is_last, chunk)
                            .map_err(anyhow::Error::msg)?;
                    if actual_hash != hashes[index] {
                        bail!("source changed while preparing share");
                    }
                    connection.send(&WireMessage::ChunkData {
                        share_id: header.id,
                        index: index as u32,
                        ciphertext,
                    })?;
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
        Command::Peers => println!("No peers discovered"),
        Command::Bench { bytes } => {
            let start = std::time::Instant::now();
            let mut data = vec![0u8; bytes];
            let mut hasher = blake3::Hasher::new();
            hasher.update(&data);
            let hash = hasher.finalize();
            data.fill(0);
            println!(
                "bytes={} hash={} elapsed={:?}",
                bytes,
                hex(hash.as_bytes()),
                start.elapsed()
            );
        }
        Command::Listen {
            address,
            output,
            database,
        } => {
            let server = TcpTransport::listen(address.as_str())?;
            println!("listening on {}", server.local_addr()?);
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
            connection.send(&WireMessage::Accept {
                share_id: header.id,
                have: Bitmap::new(header.chunk_count),
            })?;

            let mut output_file = std::fs::File::create(output)?;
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex_decode(value: &str) -> Result<Vec<u8>> {
    if value.len() % 2 != 0 {
        bail!("share id must contain an even number of hex characters");
    }
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).map_err(Into::into))
        .collect()
}
