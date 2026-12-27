//! What the app does with nobody at the window: receiving files from the user's own
//! devices and contacts, if they turned that on, and keeping chosen directories in
//! line with synced folders. `Desktop::wait_news` tells the screens and the shell.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sharely_ffi::{SharelyError, TransferWatch};

use crate::args::{hex, unhex};
use crate::commands::{Progress, random_id};
use crate::{Desktop, Failure, Reply, Transfer, json as records, lock, text_path};

const NEWS_KEPT: usize = 50;
/// How often a paused or stopped thread looks again.
const TICK: Duration = Duration::from_millis(250);
/// After a nearby receive failed, for example since another program has the port.
const NEARBY_RETRY: Duration = Duration::from_secs(10);
const INBOX_EVERY: Duration = Duration::from_secs(60);
const DIRECTORIES_EVERY: Duration = Duration::from_secs(30);
const CRASH_REPORTS_EVERY: Duration = Duration::from_secs(60 * 60);

/// What happened, numbered, for whoever asks. Old entries are dropped.
#[derive(Default)]
pub(crate) struct News {
    last: u64,
    items: VecDeque<(u64, Value)>,
}

impl Desktop {
    /// Start the background work. It goes on until `stop`.
    pub fn start(self: &Arc<Self>) {
        let app = self.clone();
        let nearby = std::thread::spawn(move || app.receive_nearby_always());
        *lock(&self.nearby_worker) = Some(nearby);
        let app = self.clone();
        std::thread::spawn(move || app.look_regularly());
        let app = self.clone();
        std::thread::spawn(move || app.follow_requests());
        let app = self.clone();
        std::thread::spawn(move || app.follow_chats());
    }

    /// End the background work and any receive in progress; what arrived is kept.
    /// Returns once the background nearby receive has let go of its port, which takes
    /// a moment. A directory being synced is not waited for: that can take long.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        for transfer in lock(&self.transfers).values() {
            transfer.watch.cancel();
        }
        self.news_came.notify_all();
        let nearby = lock(&self.nearby_worker).take();
        if let Some(nearby) = nearby {
            let _ = nearby.join();
        }
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Tell whoever waits for news.
    pub fn tell(&self, news: Value) {
        let mut all = lock(&self.news);
        all.last += 1;
        let number = all.last;
        all.items.push_back((number, news));
        if all.items.len() > NEWS_KEPT {
            all.items.pop_front();
        }
        self.news_came.notify_all();
    }

    /// News after number `after`, waiting up to `wait` for some. Without `after`, only
    /// the number to start from.
    pub fn wait_news(&self, after: Option<u64>, wait: Duration) -> Value {
        let mut all = lock(&self.news);
        let Some(after) = after else {
            return json!({ "last": all.last, "items": [] });
        };
        if all.last <= after && !self.stopped() {
            let nothing = |all: &mut News| all.last <= after && !self.stopped();
            all = match self.news_came.wait_timeout_while(all, wait, nothing) {
                Ok((all, _)) => all,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
        let items = all.items.iter().filter(|(number, _)| *number > after);
        json!({
            "last": all.last,
            "items": items.map(|(_, news)| news.clone()).collect::<Vec<_>>(),
        })
    }

    fn receives_always(&self) -> bool {
        self.settings().background && !self.stopped() && self.manual.load(Ordering::Acquire) == 0
    }

    fn receive_nearby_always(self: &Arc<Self>) {
        while !self.stopped() {
            if !self.receives_always() {
                std::thread::sleep(TICK);
                continue;
            }
            let received = self.downloads().and_then(|downloads| {
                self.transfer_as("background", |watch| {
                    let _turn = lock(&self.nearby_turn);
                    // The switch may have moved while this waited for its turn.
                    if !self.receives_always() {
                        return Err(SharelyError::Cancelled("paused".into()));
                    }
                    let client = &self.nearby_client;
                    client.receive_file_from_known_devices(downloads, random_id(), Some(watch))
                })
            });
            match received {
                Ok(summary) => self.tell(json!({ "kind": "received", "file": summary })),
                Err(failure) if failure.kind == "cancelled" => {}
                Err(_) => self.sleep(NEARBY_RETRY),
            }
        }
    }

    /// Wait, but not past `stop`.
    pub(crate) fn sleep(&self, time: Duration) {
        let until = Instant::now() + time;
        while !self.stopped() && Instant::now() < until {
            std::thread::sleep(TICK);
        }
    }

    /// Make room for a receive the user asked for: only one can listen at a time.
    /// Fails if a file is arriving in the background just now.
    pub(crate) fn pause_background(&self) -> Result<Paused<'_>, Failure> {
        self.manual.fetch_add(1, Ordering::AcqRel);
        let paused = Paused(self);
        if let Some(transfer) = lock(&self.transfers).get("background") {
            if lock(&transfer.progress).is_some() {
                return Err(Failure::new("A file is arriving now. Try again after it."));
            }
            transfer.watch.cancel();
        }
        Ok(paused)
    }

    /// Stop waiting in the background, after the user turned that off.
    pub(crate) fn end_background_wait(&self) {
        if let Some(transfer) = lock(&self.transfers).get("background")
            && lock(&transfer.progress).is_none()
        {
            transfer.watch.cancel();
        }
    }

    fn look_regularly(self: &Arc<Self>) {
        let mut inbox_due = Instant::now();
        let mut directories_due = Instant::now();
        // Not tried again until the app restarts; the Inbox still shows them.
        let mut given_up = HashSet::new();
        let mut crash_reports_due = Instant::now();
        while !self.stopped() {
            if Instant::now() >= crash_reports_due {
                // Kept ones wait for an account and a connection.
                self.send_crash_reports();
                crash_reports_due = Instant::now() + CRASH_REPORTS_EVERY;
            }
            if Instant::now() >= inbox_due && self.settings().background {
                self.empty_inbox(&mut given_up);
                inbox_due = Instant::now() + INBOX_EVERY;
            }
            if Instant::now() >= directories_due {
                let chosen: Vec<_> = self.settings().directories.keys().cloned().collect();
                for id in chosen {
                    // The outcome is kept for the Folders screen.
                    let _ = self.sync_directory(&id);
                }
                directories_due = Instant::now() + DIRECTORIES_EVERY;
            }
            std::thread::sleep(TICK);
        }
    }

    pub(crate) fn online(&self) -> bool {
        self.settings().server_url.is_some() && matches!(self.client.own_account(), Ok(Some(_)))
    }

    /// Receive what own devices and contacts left in the mailbox.
    fn empty_inbox(&self, given_up: &mut HashSet<Vec<u8>>) {
        if !self.online() {
            return;
        }
        let Ok(waiting) = self.client.mailbox_inbox() else {
            return; // Offline: next time.
        };
        for entry in waiting {
            // Synced folders' files are fetched there; a sender without a name is
            // nobody this account knows.
            if entry.folder_title.is_some()
                || entry.sender_name.is_none()
                || given_up.contains(&entry.share_id)
                || !self.settings().background
                || self.stopped()
            {
                continue;
            }
            match self.receive_mailbox(entry.share_id.clone(), &hex(&entry.share_id)) {
                Ok(file) => self.tell(json!({ "kind": "received", "file": file })),
                Err(failure) if matches!(failure.kind, "network" | "cancelled" | "busy") => {}
                Err(failure) => {
                    given_up.insert(entry.share_id);
                    self.tell(json!({
                        "kind": "problem",
                        "message": format!("A file could not be received: {}", failure.message),
                    }));
                }
            }
        }
    }

    /// Download a mailbox share, unless that is already going on.
    pub(crate) fn receive_mailbox(&self, share: Vec<u8>, key: &str) -> Reply {
        self.receive_share(share, key, None)
    }

    /// The same, or with `sender` a file that this account brought in a chat.
    pub(crate) fn receive_share(&self, share: Vec<u8>, key: &str, sender: Option<String>) -> Reply {
        if !lock(&self.arriving).insert(share.clone()) {
            return Err(Failure {
                kind: "busy",
                message: "That file is already arriving.".into(),
            });
        }
        let received = self.downloads().and_then(|downloads| {
            let client = &self.transfer_client;
            self.transfer_as(key, |watch| match sender {
                Some(sender) => {
                    client.receive_chat_file(sender, share.clone(), downloads, Some(watch))
                }
                None => client.receive_from_mailbox(share.clone(), downloads, Some(watch)),
            })
        });
        lock(&self.arriving).remove(&share);
        received
    }

    /// Move a file under `key`, so `transfer` and `cancel_transfer` can find it.
    pub(crate) fn transfer_as(
        &self,
        key: &str,
        work: impl FnOnce(Arc<TransferWatch>) -> Result<sharely_ffi::ShareSummary, SharelyError>,
    ) -> Reply {
        let progress = Arc::new(Mutex::new(None));
        let watch = TransferWatch::new(Some(Arc::new(Progress(progress.clone()))));
        {
            let mut transfers = lock(&self.transfers);
            if transfers.contains_key(key) {
                return Err(Failure::new("That transfer is already running."));
            }
            let watch = watch.clone();
            transfers.insert(key.to_owned(), Transfer { watch, progress });
        }
        let received = work(watch);
        lock(&self.transfers).remove(key);
        Ok(records::summary(&received?))
    }

    /// Keep `directory` in line with the synced folder `id` from now on, or no longer.
    /// Nothing is deleted on either side by this.
    pub(crate) fn set_directory(&self, id: &str, directory: Option<PathBuf>) -> Reply {
        unhex(id).ok_or_else(|| Failure::new("That is not a folder's id."))?;
        let directory = match directory {
            Some(directory) => Some(self.usable_directory(id, &directory)?),
            None => None,
        };
        let mut settings = self.settings();
        match directory {
            Some(directory) => settings.directories.insert(id.to_owned(), directory),
            None => settings.directories.remove(id),
        };
        settings.save()?;
        drop(settings);
        lock(&self.directory_states).remove(id);
        Ok(Value::Null)
    }

    /// Two folders in one directory would each take the other's files for new ones, and
    /// the app's own data must not be uploaded.
    fn usable_directory(&self, id: &str, directory: &Path) -> Result<PathBuf, Failure> {
        let directory = directory
            .canonicalize()
            .ok()
            .filter(|directory| directory.is_dir())
            .ok_or_else(|| Failure::new("That is not a folder."))?;
        let overlaps = |other: &Path| {
            let other = other.canonicalize().unwrap_or_else(|_| other.to_owned());
            directory.starts_with(&other) || other.starts_with(&directory)
        };
        if overlaps(&self.data) {
            return Err(Failure::new(
                "Sharely keeps its own data there. Choose another folder.",
            ));
        }
        let settings = self.settings();
        let mut others = settings
            .directories
            .iter()
            .filter(|(other, _)| *other != id);
        if others.any(|(_, other)| overlaps(other)) {
            return Err(Failure::new(
                "Another synced folder is kept there. Choose another folder.",
            ));
        }
        Ok(directory)
    }

    /// Bring a chosen directory and its folder in line now.
    pub(crate) fn sync_directory(&self, id: &str) -> Reply {
        let _turn = lock(&self.directory_turn);
        let Some(directory) = self.settings().directories.get(id).cloned() else {
            return Err(Failure::new("This folder is not kept on this computer."));
        };
        if !self.online() {
            return Err(Failure::new("An account and a server are needed to sync."));
        }
        let bodies = PathBuf::from(self.folder("folder-files")?);
        let id_bytes = unhex(id).unwrap_or_default();
        // Files on the way keep their client busy, so not the screens' one.
        let result = self
            .transfer_client
            .sync_directory(id_bytes, &directory, &bodies, |ids| {
                let ids = records::list(ids, |id| json!(hex(id)));
                self.tell(json!({ "kind": "documents", "ids": ids }));
            });
        let (state, changed) = match &result {
            Ok(report) => (
                json!({
                    "conflicts": report.conflicts,
                    "skipped": records::list(&report.skipped, |(path, reason)| {
                        json!({ "path": path, "reason": reason })
                    }),
                }),
                !(report.downloaded.is_empty()
                    && report.uploaded.is_empty()
                    && report.deleted_on_disk.is_empty()
                    && report.deleted_in_folder.is_empty()
                    && report.conflicts.is_empty()),
            ),
            Err(error) => (json!({ "error": error.to_string() }), false),
        };
        let known = lock(&self.directory_states).insert(id.to_owned(), state.clone());
        if changed || known.as_ref() != Some(&state) {
            self.tell(json!({ "kind": "folder", "id": id }));
        }
        result.map(|_| state).map_err(Failure::from)
    }

    /// Where a folder is kept on this computer and how its last sync went, or null.
    pub(crate) fn directory(&self, id: &str) -> Value {
        match self.settings().directories.get(id) {
            Some(directory) => json!({
                "directory": text_path(directory),
                "state": lock(&self.directory_states).get(id),
            }),
            None => Value::Null,
        }
    }
}

/// While this lives, nothing is received nearby in the background.
pub(crate) struct Paused<'a>(&'a Desktop);

impl Drop for Paused<'_> {
    fn drop(&mut self) {
        self.0.manual.fetch_sub(1, Ordering::AcqRel);
    }
}
