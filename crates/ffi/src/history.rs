//! A history of this device's transfers, kept only on the device: what was sent
//! or received, with whom, by which route, and whether it worked. Recorded as
//! each send or receive finishes; recording never fails the transfer itself.

use std::path::Path;

use sharely_core::TransferEntry;
use sharely_core::mailbox::BackgroundSend;

use crate::{SharelyClient, SharelyError, operation_error};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TransferDirection {
    Sent,
    Received,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TransferRoute {
    /// Directly over the local network.
    Nearby,
    /// Directly over the internet.
    Internet,
    /// Through the server mailbox.
    Mailbox,
    /// A share link.
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TransferRecord {
    pub id: i64,
    pub direction: TransferDirection,
    pub route: TransferRoute,
    /// Empty if a receive failed before the file's name was known.
    pub file_name: String,
    pub size_bytes: u64,
    /// The contact, group or device on the other end, when known.
    pub peer_name: Option<String>,
    pub peer_device_id: Vec<u8>,
    pub share_id: Vec<u8>,
    /// Where a received file was saved. It may since have been moved or deleted.
    pub path: Option<String>,
    pub succeeded: bool,
    /// Why it failed.
    pub error: Option<String>,
    /// When it finished, in Unix seconds.
    pub at_unix: i64,
}

#[uniffi::export]
impl SharelyClient {
    /// This device's transfers, newest first, at most `limit`. The history keeps
    /// the last 500.
    pub fn transfer_history(&self, limit: u32) -> Result<Vec<TransferRecord>, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        let entries = engine.transfer_history(limit).map_err(operation_error)?;
        Ok(entries.into_iter().filter_map(record).collect())
    }

    /// Forget one transfer; the file itself is untouched.
    pub fn delete_transfer(&self, id: i64) -> Result<bool, SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.delete_transfer(id).map_err(operation_error)
    }

    /// Forget every transfer; files are untouched.
    pub fn clear_transfer_history(&self) -> Result<(), SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        engine.clear_transfer_history().map_err(operation_error)
    }
}

fn record(entry: TransferEntry) -> Option<TransferRecord> {
    Some(TransferRecord {
        id: entry.id,
        direction: match entry.direction.as_str() {
            "sent" => TransferDirection::Sent,
            "received" => TransferDirection::Received,
            _ => return None,
        },
        route: match entry.route.as_str() {
            "nearby" => TransferRoute::Nearby,
            "internet" => TransferRoute::Internet,
            "mailbox" => TransferRoute::Mailbox,
            "link" => TransferRoute::Link,
            _ => return None,
        },
        file_name: entry.file_name,
        size_bytes: entry.size_bytes,
        peer_name: entry.peer_name,
        peer_device_id: entry.peer_device_id,
        share_id: entry.share_id,
        path: entry.path,
        succeeded: entry.outcome == "done",
        error: entry.error,
        at_unix: entry.at,
    })
}

/// A transfer being recorded; `SharelyClient::recorded` completes and saves it.
pub(crate) struct Draft(TransferEntry);

impl Draft {
    fn new(direction: &str, route: TransferRoute) -> Self {
        Self(TransferEntry {
            id: 0,
            direction: direction.into(),
            route: match route {
                TransferRoute::Nearby => "nearby",
                TransferRoute::Internet => "internet",
                TransferRoute::Mailbox => "mailbox",
                TransferRoute::Link => "link",
            }
            .into(),
            file_name: String::new(),
            size_bytes: 0,
            peer_name: None,
            peer_device_id: Vec::new(),
            share_id: Vec::new(),
            path: None,
            outcome: String::new(),
            error: None,
            at: 0,
        })
    }

    /// Sending `source_path`. The apps send copies they delete afterwards, so
    /// only the name and size are kept.
    pub(crate) fn send(route: TransferRoute, source_path: &str, peer: Option<String>) -> Self {
        let mut draft = Self::new("sent", route);
        let source = Path::new(source_path);
        draft.0.file_name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        draft.0.size_bytes = std::fs::metadata(source).map_or(0, |meta| meta.len());
        draft.0.peer_name = peer;
        draft
    }

    /// A mailbox send that went through the background uploader.
    fn background_send(send: &BackgroundSend) -> Self {
        let mut draft = Self::new("sent", TransferRoute::Mailbox);
        draft.0.file_name = send.file_name.clone();
        // Each chunk's ciphertext is 16 bytes longer than what it holds.
        draft.0.size_bytes = send
            .size_bytes
            .saturating_sub(16 * u64::from(send.header.chunk_count));
        draft.0.peer_name = send.peer_name.clone();
        draft.share_id(&send.header.id);
        draft
    }

    pub(crate) fn receive(route: TransferRoute) -> Self {
        Self::new("received", route)
    }

    pub(crate) fn share_id(&mut self, share_id: &[u8]) {
        self.0.share_id = share_id.to_vec();
    }

    /// The other end, as a transfer summary names it; a name already set (a
    /// contact or group chosen by the sender) is kept.
    pub(crate) fn peer(&mut self, device_id: &[u8], name: Option<&String>) {
        self.0.peer_device_id = device_id.to_vec();
        if self.0.peer_name.is_none() {
            self.0.peer_name = name.cloned();
        }
    }

    /// The file a receive saved.
    pub(crate) fn saved(&mut self, path: &str, file_name: &str) {
        let saved = Path::new(path);
        self.0.file_name = if file_name.is_empty() {
            saved
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            file_name.to_owned()
        };
        self.0.size_bytes = std::fs::metadata(saved).map_or(0, |meta| meta.len());
        self.0.path = Some(path.to_owned());
    }
}

impl SharelyClient {
    /// Run a transfer and add its outcome to the history. `finish` fills in what
    /// only a successful transfer tells.
    pub(crate) fn recorded<T>(
        &self,
        draft: Draft,
        finish: impl FnOnce(&mut Draft, &T),
        run: impl FnOnce() -> Result<T, SharelyError>,
    ) -> Result<T, SharelyError> {
        self.recorded_if(|| true, draft, finish, run)
    }

    /// As `recorded`, but leave no trace of a run that failed with `began` false.
    pub(crate) fn recorded_if<T>(
        &self,
        began: impl FnOnce() -> bool,
        draft: Draft,
        finish: impl FnOnce(&mut Draft, &T),
        run: impl FnOnce() -> Result<T, SharelyError>,
    ) -> Result<T, SharelyError> {
        let started = std::time::Instant::now();
        let result = run();
        if result.is_err() && !began() {
            return result;
        }
        let mut draft = draft;
        if let Ok(value) = &result {
            finish(&mut draft, value);
            let sent = draft.0.direction == "sent";
            self.count_transfer(sent, draft.0.size_bytes, started.elapsed());
        }
        self.record(draft, result.as_ref().err().map(ToString::to_string));
        result
    }

    /// Add a background send to the history once it is over: `error` says why the
    /// server refused it.
    pub(crate) fn record_background_send(&self, send: &BackgroundSend, error: Option<String>) {
        // Queued by a version that did not keep what the history shows.
        if !send.file_name.is_empty() {
            self.record(Draft::background_send(send), error);
        }
    }

    fn record(&self, mut draft: Draft, error: Option<String>) {
        draft.0.outcome = if error.is_none() { "done" } else { "failed" }.into();
        draft.0.error = error;
        draft.0.at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs() as i64);
        if let Ok(engine) = self.engine.lock() {
            // A history that cannot be written must not undo a transfer that worked.
            let _ = engine.record_transfer(&draft.0);
        }
    }

    /// A saved contact's name, if `contact_id` is one.
    pub(crate) fn contact_name(&self, contact_id: &[u8]) -> Option<String> {
        let id: [u8; 16] = contact_id.try_into().ok()?;
        let engine = self.engine.lock().ok()?;
        engine.contact(&id).ok().map(|contact| contact.name)
    }

    /// A recipient group's name, if `group_id` is one.
    pub(crate) fn group_name(&self, group_id: &[u8]) -> Option<String> {
        let engine = self.engine.lock().ok()?;
        engine
            .list_recipient_groups()
            .ok()?
            .into_iter()
            .find(|group| group.id.as_slice() == group_id)
            .map(|group| group.name)
    }

    /// The contact a device belongs to, if any.
    pub(crate) fn device_contact_name(&self, device_id: &[u8]) -> Option<String> {
        let id: [u8; 16] = device_id.try_into().ok()?;
        let engine = self.engine.lock().ok()?;
        engine
            .contact_for_device(&id)
            .ok()
            .flatten()
            .map(|contact| contact.name)
    }
}
