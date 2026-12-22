//! A file share's name and type, sealed in its header.

use anyhow::Result;
use crypto::KeyBytes;
use proto::{FileManifest, ShareHeader, ShareId, ShareKind};

/// Seal `name`, and a type guessed from it, so only a share's recipients can read
/// them (`crypto::manifest`).
pub fn seal_file_manifest(key: &KeyBytes, share_id: &ShareId, name: &str) -> Result<Vec<u8>> {
    let manifest = FileManifest {
        name: name.to_owned(),
        media_type: media_type_for(name).to_owned(),
    };
    crypto::manifest::seal_manifest(key, share_id, &proto::encode(&manifest)?)
        .map_err(|error| anyhow::anyhow!("{error}"))
}

/// The file name and type sealed in a file share's header, or `None` if the
/// header carries none this key opens.
pub fn open_file_manifest(header: &ShareHeader, key: &KeyBytes) -> Option<FileManifest> {
    if header.kind != ShareKind::File || header.manifest.is_empty() {
        return None;
    }
    let plaintext = crypto::manifest::open_manifest(key, &header.id, &header.manifest).ok()?;
    proto::decode(&plaintext).ok()
}

/// A MIME type for a file name's extension; `application/octet-stream` if unknown.
pub fn media_type_for(name: &str) -> &'static str {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "apk" => "application/vnd.android.package-archive",
        _ => "application/octet-stream",
    }
}
