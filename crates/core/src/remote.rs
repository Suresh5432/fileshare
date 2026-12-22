//! Clipboard and document sync through the server, in the order the protocol
//! needs: post what this device queued, then fetch and apply what others posted.
//!
//! The network is behind `SyncServer`, so this module holds no HTTP code. The
//! engine is reached through `engine()`, which may lock a mutex: the guard is
//! dropped after each call, so the lock is never held across a request.
//!
//! An item from a device missing from the cached device chain triggers one chain
//! refresh. If its sender is still unknown afterwards (a revoked device), the item
//! is recorded as seen and skipped, so it cannot block sync.

use anyhow::Result;
use crypto::keys::DeviceKeys;
use proto::DocId;
use std::ops::Deref;

use crate::ShareEngine;
use crate::account::UnknownSender;
use crate::clipboard::Clip;
use crate::documents::OpOutcome;

/// One page of a document's ops as `(seq, item)`, and whether more follow.
pub type OpPage = (Vec<(u64, Vec<u8>)>, bool);

/// The server calls sync needs. `refresh_chain` fetches the account's device chain
/// and applies it to the engine.
pub trait SyncServer {
    fn post_clip(&self, item: &[u8]) -> Result<u64>;
    /// The newest item for this device after `after`, as `(seq, item)`.
    fn poll_clip(&self, after: u64, wait_seconds: u64) -> Result<Option<(u64, Vec<u8>)>>;
    fn post_op(&self, doc_id: &DocId, item: &[u8], snapshot_through: Option<u64>) -> Result<u64>;
    /// Documents with ops after `after`, and the cursor to pass next.
    fn changes(&self, after: u64, wait_seconds: u64) -> Result<(Vec<DocId>, u64)>;
    /// One page of a document's ops after `after`, and whether more follow.
    fn ops(&self, doc_id: &DocId, after: u64) -> Result<OpPage>;
    fn refresh_chain(&self) -> Result<()>;
    /// Whether `error` is the server refusing an item's recipients (HTTP 403), as
    /// it does for items sealed to a device revoked since the chain was cached.
    fn is_refusal(&self, error: &anyhow::Error) -> bool;
}

/// Encrypt a copied item for the account's other devices and post it. Returns its
/// server sequence.
pub fn send_clip<G: Deref<Target = ShareEngine>>(
    engine: impl Fn() -> Result<G>,
    me: &DeviceKeys,
    server: &impl SyncServer,
    mime: &str,
    data: &[u8],
) -> Result<u64> {
    let item = engine()?.seal_clip(me, mime, data)?;
    match server.post_clip(&item) {
        // The server refuses items sealed to a revoked device: refresh the device
        // list and seal again for the devices left.
        Err(error) if server.is_refusal(&error) => {
            server.refresh_chain()?;
            let item = engine()?.seal_clip(me, mime, data)?;
            server.post_clip(&item)
        }
        result => result,
    }
}

/// Wait up to `wait_seconds` for a clipboard item from another device and apply
/// it. `None` when sync is off or nothing new arrived. An item that cannot be
/// opened is recorded as seen and returned as an error.
pub fn receive_clip<G: Deref<Target = ShareEngine>>(
    engine: impl Fn() -> Result<G>,
    me: &DeviceKeys,
    server: &impl SyncServer,
    wait_seconds: u64,
) -> Result<Option<Clip>> {
    if !engine()?.clipboard_sync_enabled()? {
        return Ok(None);
    }
    let after = engine()?.clipboard_last_seq()?;
    let Some((seq, item)) = server.poll_clip(after, wait_seconds)? else {
        return Ok(None);
    };
    let accept = || engine()?.accept_clip(me, seq, &item);
    match accept() {
        Err(error) if error.is::<UnknownSender>() => {
            server.refresh_chain()?;
            match accept() {
                Err(error) if error.is::<UnknownSender>() => {
                    engine()?.skip_clip(seq)?;
                    Err(error.context("clipboard item from a device not in this account"))
                }
                other => other,
            }
        }
        other => other,
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DocSyncReport {
    /// Ops this device posted.
    pub posted: u32,
    /// Ops from the server applied here.
    pub applied: u32,
    /// Ops that could not be used, with the reason. Their documents recover at the
    /// next snapshot.
    pub skipped: Vec<(DocId, String)>,
    /// Documents that changed here, for the app to refresh.
    pub changed: Vec<DocId>,
}

/// Post this device's queued ops, then wait up to `wait_seconds` for documents to
/// change on the server (no wait if anything was posted) and apply their ops. The
/// account cursor advances only once every changed document is caught up, so a
/// failure part way is retried by the next call.
pub fn sync_documents<G: Deref<Target = ShareEngine>>(
    engine: impl Fn() -> Result<G>,
    me: &DeviceKeys,
    server: &impl SyncServer,
    wait_seconds: u64,
) -> Result<DocSyncReport> {
    // Another device may have approved or removed one since the chain was cached. An
    // op sealed to the old devices would never reach a new one, so look before
    // posting. This also queues the snapshots a new device needs.
    server.refresh_chain()?;
    let mut report = DocSyncReport::default();
    let mut refreshed = false;
    'post: loop {
        // Bound first: a guard in the loop header would live for the whole loop.
        let pending = engine()?.pending_sync_ops()?;
        for op in pending {
            if let Err(error) = server.post_op(&op.doc_id, &op.item, op.snapshot_through) {
                if refreshed || !server.is_refusal(&error) {
                    return Err(error);
                }
                // Ops sealed to a device revoked elsewhere are refused. Refreshing
                // the chain drops them and queues snapshots for the devices left;
                // post those instead.
                server.refresh_chain()?;
                refreshed = true;
                continue 'post;
            }
            engine()?.mark_sync_op_posted(op.id)?;
            report.posted += 1;
        }
        break;
    }

    let cursor = engine()?.sync_cursor()?;
    let wait = if report.posted > 0 { 0 } else { wait_seconds };
    let (docs, next) = server.changes(cursor, wait)?;
    for doc_id in docs {
        loop {
            let after = engine()?.document_last_seq(&doc_id)?;
            let (ops, more) = server.ops(&doc_id, after)?;
            let fetched = ops.len();
            for (seq, item) in ops {
                let accept = || engine()?.accept_sync_op(me, &doc_id, seq, &item);
                let outcome = match accept() {
                    Err(error) if error.is::<UnknownSender>() => {
                        if !refreshed {
                            server.refresh_chain()?;
                            refreshed = true;
                        }
                        match accept() {
                            Err(error) if error.is::<UnknownSender>() => {
                                engine()?.skip_sync_op(&doc_id, seq)?;
                                OpOutcome::Skipped(error.to_string())
                            }
                            other => other?,
                        }
                    }
                    other => other?,
                };
                match outcome {
                    OpOutcome::Applied => {
                        report.applied += 1;
                        if !report.changed.contains(&doc_id) {
                            report.changed.push(doc_id);
                        }
                    }
                    OpOutcome::AlreadyApplied => {}
                    OpOutcome::Skipped(reason) => report.skipped.push((doc_id, reason)),
                }
            }
            if !more || fetched == 0 {
                break;
            }
        }
    }
    if next > cursor {
        engine()?.set_sync_cursor(next)?;
    }
    Ok(report)
}
