//! Files sent straight to one device over the internet. The sender asks, through the
//! server, and waits; here the asking is kept until the user answers.

use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard, TryLockError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use sharely_ffi::{InternetMode, RECEIVE_SIGNAL_KIND, SharelyError};

use crate::args::hex;
use crate::commands::CHUNK_SIZE;
use crate::{Desktop, Failure, Reply, lock};

/// How long a sender waits for the other device, and so how long a request counts. As in
/// the phone apps.
const SENDER_WAITS_SECS: u32 = 300;
/// How long a device that accepted waits for the sender, who is already there.
const RECEIVER_WAITS_SECS: u32 = 120;
const LOOK_EVERY: Duration = Duration::from_secs(10);

/// Another device wants to send a file, and waits for this one to accept.
pub(crate) struct Request {
    device: Vec<u8>,
    name: String,
    /// Unix seconds, by the sender's clock.
    sent_at: u64,
}

impl Request {
    fn is_current(&self) -> bool {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        self.sent_at + u64::from(SENDER_WAITS_SECS) > now.unwrap_or_default().as_secs()
    }
}

impl Desktop {
    /// How internet transfers connect; for tests, which have no internet.
    pub fn set_internet_mode(&self, mode: InternetMode) -> Result<(), Failure> {
        Ok(self.transfer_client.set_internet_mode(mode)?)
    }

    /// Where a file can go: this account's other devices, and the contacts' devices.
    pub(crate) fn internet_devices(&self) -> Reply {
        let Some(account) = self.client.own_account()? else {
            return Ok(json!([]));
        };
        let own = account.devices.iter().filter(|each| !each.is_this_device);
        let mut found: Vec<_> = own
            .map(|each| json!({ "id": hex(&each.device_id), "name": format!("My {}", each.name) }))
            .collect();
        for contact in self.client.list_contacts()? {
            for each in contact.devices.iter().filter(|each| !each.revoked) {
                let name = format!("{} ({})", contact.name, each.name);
                found.push(json!({ "id": hex(&each.device_id), "name": name }));
            }
        }
        Ok(Value::Array(found))
    }

    pub(crate) fn send_over_internet(&self, path: String, device: Vec<u8>, key: &str) -> Reply {
        let _turn = self.internet_turn()?;
        self.transfer_as(key, |watch| {
            let client = &self.transfer_client;
            client.send_file_over_internet(path, CHUNK_SIZE, device, SENDER_WAITS_SECS, Some(watch))
        })
    }

    pub(crate) fn requests(&self) -> Value {
        let mut requests = lock(&self.requests);
        requests.retain(Request::is_current);
        requests
            .iter()
            .map(|each| json!({ "device": hex(&each.device), "name": each.name }))
            .collect()
    }

    pub(crate) fn dismiss_request(&self, device: &[u8]) {
        lock(&self.requests).retain(|each| each.device != device);
    }

    pub(crate) fn accept_request(&self, device: &[u8], key: &str) -> Reply {
        let _turn = self.internet_turn()?;
        let mut requests = lock(&self.requests);
        requests.retain(Request::is_current);
        let asked = requests.iter().position(|each| each.device == device);
        let asked = asked.ok_or_else(|| Failure::new("The other device no longer waits."))?;
        requests.remove(asked);
        drop(requests);
        let downloads = self.downloads()?;
        self.transfer_as(key, |watch| {
            let client = &self.transfer_client;
            client.receive_file_over_internet(downloads, RECEIVER_WAITS_SECS, Some(watch))
        })
    }

    /// Both ends are found by this device's key, so only one can be open at a time.
    fn internet_turn(&self) -> Result<MutexGuard<'_, ()>, Failure> {
        match self.internet_turn.try_lock() {
            Ok(turn) => Ok(turn),
            Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => Err(Failure {
                kind: "busy",
                message: "Another file is going over the internet. Try again after it.".into(),
            }),
        }
    }

    /// Hear of devices that want to send, until the app stops.
    pub(crate) fn follow_requests(self: &Arc<Self>) {
        while !self.stopped.load(Ordering::Acquire) {
            if self.online() {
                // Offline, for example: next time.
                let _ = self.look_for_requests();
            }
            self.sleep(LOOK_EVERY);
        }
    }

    fn look_for_requests(self: &Arc<Self>) -> Result<(), SharelyError> {
        loop {
            let signals = self.client.receive_signals()?;
            if signals.is_empty() {
                return Ok(());
            }
            for signal in signals {
                if signal.kind != RECEIVE_SIGNAL_KIND {
                    continue;
                }
                let own = signal.contact_id.is_none();
                let name = match &signal.contact_id {
                    Some(id) => {
                        let contacts = self.client.list_contacts()?;
                        let contact = contacts.into_iter().find(|each| each.contact_id == *id);
                        contact.map_or(signal.sender_name, |contact| contact.name)
                    }
                    None => format!("Your device {}", signal.sender_name),
                };
                let device = signal.sender_device_id;
                let request = Request {
                    device: device.clone(),
                    name: name.clone(),
                    sent_at: signal.sent_at,
                };
                if !request.is_current() {
                    continue;
                }
                self.dismiss_request(&device);
                lock(&self.requests).push(request);
                // A direct connection shows the other side this computer's address, so
                // contacts are asked about even when files arrive by themselves.
                if own && self.settings().background {
                    let app = self.clone();
                    std::thread::spawn(move || app.accept_by_itself(&device, &name));
                } else {
                    self.tell(json!({ "kind": "request", "from": name }));
                }
            }
        }
    }

    fn accept_by_itself(&self, device: &[u8], name: &str) {
        match self.accept_request(device, &hex(device)) {
            Ok(file) => self.tell(json!({ "kind": "received", "file": file })),
            Err(failure) if failure.kind == "cancelled" => {}
            // Not answered yet: the user can do it when the other transfer is over.
            Err(failure) if failure.kind == "busy" => {
                self.tell(json!({ "kind": "request", "from": name }));
            }
            Err(failure) => self.tell(json!({
                "kind": "problem",
                "message": format!("A file from {name} could not be received: {}", failure.message),
            })),
        }
    }
}
