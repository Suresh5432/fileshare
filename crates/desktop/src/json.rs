//! The facade's records as the JSON the screens read.

use serde_json::{Value, json};
use sharely_ffi::{
    AccountInfo, ContactInfo, FolderFile, MailboxEntry, PeerInfo, ShareLinkInfo, ShareSummary,
    TransferRecord, UsageInfo,
};

use crate::args::hex;

pub(crate) fn list<T>(items: impl IntoIterator<Item = T>, each: impl Fn(&T) -> Value) -> Value {
    Value::Array(items.into_iter().map(|item| each(&item)).collect())
}

pub(crate) fn account(account: &AccountInfo) -> Value {
    json!({
        "user": hex(&account.user_id),
        "devices": list(&account.devices, |device| json!({
            "id": hex(&device.device_id),
            "name": device.name,
            "thisDevice": device.is_this_device,
        })),
    })
}

pub(crate) fn contact(contact: &ContactInfo) -> Value {
    json!({
        "id": hex(&contact.contact_id),
        "name": contact.name,
        "verification": contact.verification,
        "isAccount": contact.user_id.is_some(),
        "user": contact.user_id.as_deref().map(hex),
        "devices": list(&contact.devices, |device| json!({
            "name": device.name,
            "fingerprint": device.fingerprint,
            "revoked": device.revoked,
        })),
    })
}

pub(crate) fn peer(peer: &PeerInfo) -> Value {
    json!({
        "address": peer.address,
        "name": peer.name,
        "own": peer.is_own_device,
        "contact": peer.contact_id.as_deref().map(hex),
    })
}

/// A finished transfer with another device.
pub(crate) fn summary(summary: &ShareSummary) -> Value {
    json!({
        "path": summary.path,
        "fileName": summary.file_name,
        "device": hex(&summary.peer_device_id),
        "fingerprint": summary.peer_fingerprint,
        "contactName": summary.peer_contact_name,
    })
}

pub(crate) fn waiting(entry: &MailboxEntry) -> Value {
    json!({
        "share": hex(&entry.share_id),
        "from": entry.sender_name,
        "name": entry.file_name,
        "size": entry.size_bytes,
    })
}

pub(crate) fn link(link: &ShareLinkInfo) -> Value {
    json!({
        "id": hex(&link.link_id),
        "url": link.url,
        "name": link.name,
        "size": link.size_bytes,
        "expires": link.expires_at,
        "downloads": link.download_count,
        "maxDownloads": link.max_downloads,
    })
}

pub(crate) fn file(file: &FolderFile) -> Value {
    json!({
        "path": file.path,
        "size": file.size,
        "modified": file.modified,
        "onServer": file.kept_on_server || file.share_id.is_some(),
    })
}

pub(crate) fn record(record: &TransferRecord) -> Value {
    json!({
        "sent": record.direction == sharely_ffi::TransferDirection::Sent,
        "fileName": record.file_name,
        "size": record.size_bytes,
        "peer": record.peer_name,
        "path": record.path,
        "succeeded": record.succeeded,
        "error": record.error,
        "at": record.at_unix,
    })
}

pub(crate) fn usage(usage: &UsageInfo) -> Value {
    list(&usage.lines, |line| {
        json!({
            "title": line.title,
            "detail": line.detail,
            "rules": line.rules,
            "fraction": line.fraction,
            "full": line.limit_reached,
            "explanation": line.explanation,
        })
    })
}
