use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use core::ShareEngine;
use std::path::PathBuf;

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
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Send {
            file,
            chunk_size,
            database,
        } => {
            let engine = ShareEngine::open(database)?;
            let mut id = [0u8; 16];
            id.copy_from_slice(&blake3::hash(file.to_string_lossy().as_bytes()).as_bytes()[..16]);
            let (header, hashes) = engine.create_file_header(&file, chunk_size, id)?;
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
