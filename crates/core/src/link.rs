//! Share links: encrypt a file for `/l/<link_id>` and build the link.
//!
//! The server reserves the link id (`POST /v1/links`); the file is encrypted under a
//! fresh key with that id as the share id, so each chunk is bound to this link and
//! its position. The key and file name go only in the URL fragment, which browsers
//! do not send to the server. Chunks are written to files so the platform's
//! background uploader can send them.

use anyhow::{Context, Result, bail, ensure};
use crypto::{Cipher, KeyBytes, encrypt_chunk_with, random_key};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The cipher link pages decrypt fastest in WebAssembly.
pub const LINK_CIPHER: Cipher = Cipher::ChaCha20Poly1305;

pub struct LinkUpload {
    pub key: Zeroizing<KeyBytes>,
    pub cipher: Cipher,
    pub chunk_size: u32,
    pub chunk_count: u32,
    /// Total ciphertext bytes; what `POST /v1/links` takes as `size_bytes`.
    pub size_bytes: u64,
    /// One file per chunk, in order. Upload each to `/v1/links/<id>/chunks/<i>`.
    pub chunk_paths: Vec<PathBuf>,
}

/// Chunk count and ciphertext size for a file, so the link can be reserved before
/// encrypting.
pub fn link_layout(plaintext_len: u64, chunk_size: u32) -> Result<(u32, u64)> {
    ensure!(chunk_size > 0, "chunk size must be greater than zero");
    let chunk_size = u64::from(chunk_size);
    let chunks = plaintext_len.div_ceil(chunk_size);
    let count = u32::try_from(chunks).context("file has too many chunks")?;
    Ok((count, plaintext_len + chunks * 16))
}

/// Encrypt `source` for link `link_id`, writing chunk files into `out_dir`. Reads
/// one chunk at a time.
pub fn prepare_link_upload(
    source: &Path,
    chunk_size: u32,
    link_id: &[u8; 16],
    out_dir: &Path,
) -> Result<LinkUpload> {
    let len = std::fs::metadata(source)?.len();
    let (chunk_count, size_bytes) = link_layout(len, chunk_size)?;
    std::fs::create_dir_all(out_dir)?;
    let key = Zeroizing::new(random_key());
    let mut file = File::open(source)?;
    let mut buffer = Zeroizing::new(vec![0u8; chunk_size as usize]);
    let mut chunk_paths = Vec::with_capacity(chunk_count as usize);
    let mut written = 0u64;
    for index in 0..chunk_count {
        let want = (len - u64::from(index) * u64::from(chunk_size)).min(u64::from(chunk_size));
        let plaintext = &mut buffer[..want as usize];
        file.read_exact(plaintext)
            .context("source changed while encrypting")?;
        let (ciphertext, _) = encrypt_chunk_with(
            LINK_CIPHER,
            &key,
            link_id,
            index,
            index + 1 == chunk_count,
            plaintext,
        )
        .map_err(anyhow::Error::msg)?;
        let path = out_dir.join(format!("chunk-{index:07}"));
        File::create(&path)?.write_all(&ciphertext)?;
        written += ciphertext.len() as u64;
        chunk_paths.push(path);
    }
    ensure!(
        written == size_bytes,
        "ciphertext size does not match the layout"
    );
    Ok(LinkUpload {
        key,
        cipher: LINK_CIPHER,
        chunk_size,
        chunk_count,
        size_bytes,
        chunk_paths,
    })
}

const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let n = (u32::from(group[0]) << 16)
            | (u32::from(*group.get(1).unwrap_or(&0)) << 8)
            | u32::from(*group.get(2).unwrap_or(&0));
        let chars = group.len() + 1;
        for i in 0..chars {
            out.push(BASE64URL[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

pub fn from_base64url(text: &str) -> Result<Vec<u8>> {
    let mut bits = 0u32;
    let mut count = 0;
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for byte in text.bytes() {
        let value = BASE64URL
            .iter()
            .position(|&c| c == byte)
            .context("invalid base64url")? as u32;
        bits = (bits << 6) | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    ensure!(text.len() % 4 != 1, "invalid base64url length");
    Ok(out)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `https://server/l/<id>#k=<key>&n=<name>`. `base_url` is the server's origin.
pub fn link_url(base_url: &str, link_id: &[u8; 16], key: &KeyBytes, file_name: &str) -> String {
    format!(
        "{}/l/{}#k={}&n={}",
        base_url.trim_end_matches('/'),
        hex(link_id),
        base64url(key),
        base64url(file_name.as_bytes())
    )
}

pub struct ParsedLink {
    pub link_id: [u8; 16],
    pub key: Zeroizing<KeyBytes>,
    pub file_name: String,
}

pub fn parse_link_url(url: &str) -> Result<ParsedLink> {
    let (before, fragment) = url.split_once('#').context("link has no key")?;
    let id = before
        .trim_end_matches('/')
        .rsplit_once("/l/")
        .map(|(_, id)| id)
        .context("not a share link")?;
    ensure!(
        id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "invalid link id"
    );
    let mut link_id = [0u8; 16];
    for (i, byte) in link_id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&id[i * 2..i * 2 + 2], 16)?;
    }
    let mut key = None;
    let mut file_name = String::from("shared-file");
    for pair in fragment.split('&') {
        match pair.split_once('=') {
            Some(("k", value)) => {
                let bytes = Zeroizing::new(from_base64url(value)?);
                let array: KeyBytes = bytes.as_slice().try_into().context("invalid key")?;
                key = Some(Zeroizing::new(array));
            }
            Some(("n", value)) => file_name = String::from_utf8(from_base64url(value)?)?,
            _ => {}
        }
    }
    let Some(key) = key else {
        bail!("link has no key")
    };
    Ok(ParsedLink {
        link_id,
        key,
        file_name,
    })
}

/// A link uploaded and live.
pub struct UploadedLink {
    pub link_id: [u8; 16],
    pub key: Zeroizing<KeyBytes>,
    /// The source's file name; it travels only in the URL fragment.
    pub file_name: String,
    pub chunk_count: u32,
    pub size_bytes: u64,
}

/// Turn `source` into a live link. `reserve(chunk_count, size_bytes)` asks the server
/// for a link id, `upload` stores each ciphertext chunk, and `complete` makes the
/// link live. Chunk files are staged in `work_dir`, which is removed afterwards
/// whether or not the upload succeeds. Build the URL with `link_url`.
pub fn upload_link(
    source: &Path,
    chunk_size: u32,
    work_dir: &Path,
    reserve: impl FnOnce(u32, u64) -> Result<[u8; 16]>,
    mut upload: impl FnMut(&[u8; 16], u32, &[u8]) -> Result<()>,
    complete: impl FnOnce(&[u8; 16]) -> Result<()>,
) -> Result<UploadedLink> {
    let len = std::fs::metadata(source)?.len();
    let (chunk_count, size_bytes) = link_layout(len, chunk_size)?;
    let link_id = reserve(chunk_count, size_bytes)?;
    let result = (|| {
        let prepared = prepare_link_upload(source, chunk_size, &link_id, work_dir)?;
        ensure!(
            prepared.chunk_count == chunk_count && prepared.size_bytes == size_bytes,
            "source changed while encrypting"
        );
        for (index, path) in prepared.chunk_paths.iter().enumerate() {
            let index = index as u32;
            upload(&link_id, index, &std::fs::read(path)?)
                .with_context(|| format!("upload chunk {index}"))?;
            // Each chunk file is only needed until it is uploaded.
            let _ = std::fs::remove_file(path);
        }
        complete(&link_id)?;
        Ok(prepared.key)
    })();
    let _ = std::fs::remove_dir_all(work_dir);
    Ok(UploadedLink {
        link_id,
        key: result?,
        file_name: source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        chunk_count,
        size_bytes,
    })
}

/// Download and decrypt a link into `output`, given the layout the server reports
/// for it. `fetch(index)` returns chunk `index`'s ciphertext. Every chunk is
/// authenticated under the link's key with its index and last-chunk flag, so the
/// server cannot alter, reorder or truncate the file. Returns the plaintext size.
pub fn download_link(
    link: &ParsedLink,
    cipher_id: u16,
    chunk_size: u32,
    chunk_count: u32,
    output: &Path,
    mut fetch: impl FnMut(u32) -> Result<Vec<u8>>,
) -> Result<u64> {
    let cipher = Cipher::from_id(cipher_id).context("link uses an unknown cipher")?;
    ensure!(
        chunk_size > 0 && chunk_size <= 16 * 1024 * 1024 - 64,
        "link has an invalid chunk size"
    );
    ensure!(chunk_count <= 1_000_000, "link has too many chunks");
    let mut file = File::create(output)?;
    let mut written = 0u64;
    for index in 0..chunk_count {
        let ciphertext = fetch(index).with_context(|| format!("download chunk {index}"))?;
        ensure!(
            ciphertext.len() <= chunk_size as usize + 16,
            "chunk {index} is larger than the link allows"
        );
        let is_last = index + 1 == chunk_count;
        let plaintext = crypto::decrypt_chunk_with(
            cipher,
            &link.key,
            &link.link_id,
            index,
            is_last,
            &ciphertext,
        )
        .map_err(|_| anyhow::anyhow!("chunk {index} failed authentication"))?;
        ensure!(
            is_last || plaintext.len() == chunk_size as usize,
            "chunk {index} has the wrong size"
        );
        file.write_all(&plaintext)?;
        written += plaintext.len() as u64;
    }
    file.sync_all()?;
    Ok(written)
}

/// A file name from a link, safe to create inside a download directory: no path
/// separators, no leading dots, no control characters, at most 200 bytes.
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim();
    let mut out = String::new();
    for c in cleaned.chars() {
        if out.len() + c.len_utf8() > 200 {
            break;
        }
        out.push(c);
    }
    if out.is_empty() {
        "shared-file".into()
    } else {
        out
    }
}

/// `directory/name`, or `name (1)`, `name (2)`… if that file already exists.
pub fn unused_path(directory: &Path, name: &str) -> PathBuf {
    let candidate = directory.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    (1..)
        .map(|n| directory.join(format!("{stem} ({n}){extension}")))
        .find(|path| !path.exists())
        .expect("some numbered name is free")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crypto::decrypt_chunk_with;

    #[test]
    fn an_uploaded_link_downloads_and_tampering_is_caught() {
        use std::cell::RefCell;
        use std::collections::HashMap;
        let dir = std::env::temp_dir().join(format!("sharely-link-up-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("notes.txt");
        let data: Vec<u8> = (0..5000u32).map(|i| (i % 249) as u8).collect();
        std::fs::write(&source, &data).unwrap();
        let stored: RefCell<HashMap<u32, Vec<u8>>> = RefCell::default();
        let work = dir.join("work");
        let link = upload_link(
            &source,
            2048,
            &work,
            |count, size| {
                assert_eq!((count, size), (3, 5000 + 3 * 16));
                Ok([9; 16])
            },
            |id, index, ciphertext| {
                assert_eq!(id, &[9; 16]);
                stored.borrow_mut().insert(index, ciphertext.to_vec());
                Ok(())
            },
            |_| Ok(()),
        )
        .unwrap();
        assert!(!work.exists(), "staged chunks are removed");
        assert_eq!(link.file_name, "notes.txt");
        let url = link_url(
            "https://share.example",
            &link.link_id,
            &link.key,
            &link.file_name,
        );
        let parsed = parse_link_url(&url).unwrap();
        let output = dir.join("out.txt");
        let fetch = |index: u32| Ok(stored.borrow()[&index].clone());
        let size = download_link(&parsed, LINK_CIPHER.id(), 2048, 3, &output, fetch).unwrap();
        assert_eq!(size, 5000);
        assert_eq!(std::fs::read(&output).unwrap(), data);

        // Dropping the last chunk, swapping two, or a wrong key all fail.
        assert!(download_link(&parsed, LINK_CIPHER.id(), 2048, 2, &output, fetch).is_err());
        let swapped = |index: u32| Ok(stored.borrow()[&(1 - index.min(1))].clone());
        assert!(download_link(&parsed, LINK_CIPHER.id(), 2048, 3, &output, swapped).is_err());
        let mut wrong = parse_link_url(&url).unwrap();
        wrong.key[0] ^= 1;
        assert!(download_link(&wrong, LINK_CIPHER.id(), 2048, 3, &output, fetch).is_err());

        // A failed upload still removes the staged chunks.
        let failed = upload_link(
            &source,
            2048,
            &work,
            |_, _| Ok([9; 16]),
            |_, _, _| anyhow::bail!("network down"),
            |_| Ok(()),
        );
        assert!(failed.is_err());
        assert!(!work.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_from_links_cannot_escape_the_download_directory() {
        assert_eq!(safe_file_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_file_name("..\\win.ini"), "_win.ini");
        assert_eq!(safe_file_name(".bashrc"), "bashrc");
        assert_eq!(safe_file_name("a\nb\u{0}c"), "a_b_c");
        assert_eq!(safe_file_name("   "), "shared-file");
        assert_eq!(safe_file_name("Résumé 2026.pdf"), "Résumé 2026.pdf");
        assert!(safe_file_name(&"é".repeat(300)).len() <= 200);

        let dir = std::env::temp_dir().join(format!("sharely-link-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unused_path(&dir, "a.txt"), dir.join("a.txt"));
        std::fs::write(dir.join("a.txt"), b"").unwrap();
        assert_eq!(unused_path(&dir, "a.txt"), dir.join("a (1).txt"));
        std::fs::write(dir.join("a (1).txt"), b"").unwrap();
        assert_eq!(unused_path(&dir, "a.txt"), dir.join("a (2).txt"));
        std::fs::write(dir.join("README"), b"").unwrap();
        assert_eq!(unused_path(&dir, "README"), dir.join("README (1)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn base64url_round_trips_every_length() {
        for len in 0..40 {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(from_base64url(&base64url(&bytes)).unwrap(), bytes);
        }
        assert_eq!(base64url(b"\xfb\xff"), "-_8");
        assert!(from_base64url("a").is_err());
        assert!(from_base64url("ab+c").is_err());
    }

    #[test]
    fn links_round_trip_and_name_stays_in_the_fragment() {
        let key = [5u8; 32];
        let url = link_url(
            "https://share.example/",
            &[0xab; 16],
            &key,
            "Résumé 2026.pdf",
        );
        let (path, fragment) = url.split_once('#').unwrap();
        assert_eq!(path, format!("https://share.example/l/{}", "ab".repeat(16)));
        assert!(!path.contains("sum"), "the name is not in the path");
        assert!(fragment.starts_with("k="));
        let parsed = parse_link_url(&url).unwrap();
        assert_eq!(parsed.link_id, [0xab; 16]);
        assert_eq!(*parsed.key, key);
        assert_eq!(parsed.file_name, "Résumé 2026.pdf");
        assert!(parse_link_url(path).is_err());
    }

    #[test]
    fn prepared_chunks_decrypt_in_order_only() {
        let dir = std::env::temp_dir().join(format!("sharely-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("file.bin");
        let data: Vec<u8> = (0..2500u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&source, &data).unwrap();
        let upload = prepare_link_upload(&source, 1000, &[3; 16], &dir.join("out")).unwrap();
        assert_eq!(upload.chunk_count, 3);
        assert_eq!(upload.size_bytes, 2500 + 3 * 16);
        assert_eq!(link_layout(2500, 1000).unwrap(), (3, 2548));
        let mut plain = Vec::new();
        for (index, path) in upload.chunk_paths.iter().enumerate() {
            let ciphertext = std::fs::read(path).unwrap();
            let is_last = index == 2;
            plain.extend_from_slice(
                &decrypt_chunk_with(
                    LINK_CIPHER,
                    &upload.key,
                    &[3; 16],
                    index as u32,
                    is_last,
                    &ciphertext,
                )
                .unwrap(),
            );
            // Bound to its link and its position.
            assert!(
                decrypt_chunk_with(
                    LINK_CIPHER,
                    &upload.key,
                    &[4; 16],
                    index as u32,
                    is_last,
                    &ciphertext
                )
                .is_err()
            );
            assert!(
                decrypt_chunk_with(
                    LINK_CIPHER,
                    &upload.key,
                    &[3; 16],
                    index as u32,
                    !is_last,
                    &ciphertext
                )
                .is_err()
            );
        }
        assert_eq!(plain, data);
        // An empty file is a link with no chunks.
        std::fs::write(&source, b"").unwrap();
        let empty = prepare_link_upload(&source, 1000, &[3; 16], &dir.join("empty")).unwrap();
        assert_eq!((empty.chunk_count, empty.size_bytes), (0, 0));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The share-link page's tests decrypt these with the WebAssembly build. If the
    /// chunk format changes, regenerate with `UPDATE_LINK_VECTORS=1 cargo test`.
    #[test]
    fn web_link_test_vectors_match_the_native_format() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-link/test/vectors.json");
        let key = [0x42u8; 32];
        let link_id = [0x17u8; 16];
        let plaintext = b"Sharely link test vector: the quick brown fox jumps over the lazy dog.";
        let chunks: Vec<String> = plaintext
            .chunks(32)
            .enumerate()
            .map(|(index, chunk)| {
                let is_last = index == plaintext.len().div_ceil(32) - 1;
                hex(
                    &encrypt_chunk_with(LINK_CIPHER, &key, &link_id, index as u32, is_last, chunk)
                        .unwrap()
                        .0,
                )
            })
            .collect();
        let expected = format!(
            "{{\n  \"url\": \"{}\",\n  \"cipher\": {},\n  \"plaintext_hex\": \"{}\",\n  \"chunks_hex\": [\n{}\n  ]\n}}\n",
            link_url("https://share.example", &link_id, &key, "fox & dog.txt"),
            LINK_CIPHER.id(),
            hex(plaintext),
            chunks
                .iter()
                .map(|chunk| format!("    \"{chunk}\""))
                .collect::<Vec<_>>()
                .join(",\n")
        );
        if std::env::var("UPDATE_LINK_VECTORS").as_deref() == Ok("1") {
            std::fs::write(&path, &expected).unwrap();
        }
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert_eq!(
            committed, expected,
            "apps/web-link/test/vectors.json is stale; run UPDATE_LINK_VECTORS=1 cargo test -p sharely-core"
        );
    }
}
