//! Progress and cancellation for a transfer in flight.
//!
//! A [`Watch`] goes with one receive or send. It reports to the watch as chunks land
//! or go out, and stops at the next chunk once it is cancelled. Cancelling also runs any
//! hooks the transport registered, for example shutting a socket down, so a
//! receive blocked on a read or on a sender that never connects wakes at once.
//! A paused one waits before its next chunk; the other side waits with it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

/// How far a transfer has come, in chunks of the share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Chunks the receiver holds, including any kept from an earlier attempt or another
    /// route; in a send, also those just sent.
    pub chunks_done: u32,
    pub chunk_count: u32,
    /// Every chunk but the last is this size, so `chunks_done * chunk_size`
    /// bounds the bytes held.
    pub chunk_size: u32,
}

/// The error a cancelled transfer ends with; find it with
/// `error.downcast_ref::<Cancelled>()` or [`is_cancelled`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the transfer was cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Whether `error` comes from a cancelled transfer, at any depth.
pub fn is_cancelled(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| cause.is::<Cancelled>())
}

type Listener = Box<dyn Fn(Progress) + Send + Sync>;
type Hook = Box<dyn FnOnce() + Send>;

/// Progress reporting and cancellation for one transfer. The default reports
/// nowhere and is never cancelled.
#[derive(Default)]
pub struct Watch {
    listener: Option<Listener>,
    cancelled: AtomicBool,
    hooks: Mutex<Vec<Hook>>,
    paused: Mutex<bool>,
    changed: Condvar,
}

impl Watch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Report progress to `listener`, from the thread running the transfer.
    pub fn with_listener(listener: impl Fn(Progress) + Send + Sync + 'static) -> Self {
        Self {
            listener: Some(Box::new(listener)),
            ..Self::default()
        }
    }

    /// Stop the transfer. Safe from any thread, and more than once; chunks
    /// already received are kept for the next attempt.
    pub fn cancel(&self) {
        if self.cancelled.swap(true, Ordering::SeqCst) {
            return;
        }
        // With the lock, so that a paused transfer cannot miss it.
        drop(self.paused.lock().unwrap_or_else(|e| e.into_inner()));
        self.changed.notify_all();
        let hooks = std::mem::take(&mut *self.hooks.lock().unwrap_or_else(|e| e.into_inner()));
        for hook in hooks {
            hook();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Hold the transfer before its next chunk, or let it go on. Safe from any thread.
    pub fn set_paused(&self, paused: bool) {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = paused;
        self.changed.notify_all();
    }

    pub fn is_paused(&self) -> bool {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wait while the transfer is paused, and fail with [`Cancelled`] once it is cancelled.
    pub fn check(&self) -> anyhow::Result<()> {
        let mut paused = self.paused.lock().unwrap_or_else(|e| e.into_inner());
        while *paused && !self.is_cancelled() {
            paused = self.changed.wait(paused).unwrap_or_else(|e| e.into_inner());
        }
        drop(paused);
        if self.is_cancelled() {
            Err(Cancelled.into())
        } else {
            Ok(())
        }
    }

    /// Run `hook` when the transfer is cancelled, or now if it already is.
    /// Used to wake a blocked transport.
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        let mut hooks = self.hooks.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_cancelled() {
            drop(hooks);
            hook();
        } else {
            hooks.push(Box::new(hook));
        }
    }

    /// Drop the hooks registered so far, once the resources they act on are
    /// gone.
    pub fn clear_hooks(&self) {
        self.hooks.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn report(&self, progress: Progress) {
        if let Some(listener) = &self.listener {
            listener(progress);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn cancel_runs_hooks_once_and_late_hooks_at_once() {
        let runs = Arc::new(AtomicU32::new(0));
        let watch = Watch::new();
        let counter = runs.clone();
        watch.on_cancel(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        assert!(watch.check().is_ok());
        watch.cancel();
        watch.cancel();
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        let counter = runs.clone();
        watch.on_cancel(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        let error = watch.check().unwrap_err().context("receive");
        assert!(is_cancelled(&error));
    }

    #[test]
    fn a_paused_transfer_waits_until_it_goes_on_or_is_cancelled() {
        for cancel in [false, true] {
            let watch = Arc::new(Watch::new());
            watch.set_paused(true);
            let (done, ended) = std::sync::mpsc::channel();
            let held = watch.clone();
            std::thread::spawn(move || done.send(held.check().is_ok()));
            let wait = std::time::Duration::from_millis(100);
            assert!(ended.recv_timeout(wait).is_err(), "it did not wait");
            if cancel {
                watch.cancel();
            } else {
                watch.set_paused(false);
            }
            let went_on = ended.recv_timeout(std::time::Duration::from_secs(5));
            assert_eq!(went_on, Ok(!cancel));
        }
    }

    #[test]
    fn progress_reaches_the_listener() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let watch = Watch::with_listener(move |progress| sink.lock().unwrap().push(progress));
        let progress = Progress {
            chunks_done: 1,
            chunk_count: 2,
            chunk_size: 8,
        };
        watch.report(progress);
        assert_eq!(*seen.lock().unwrap(), vec![progress]);
    }
}
