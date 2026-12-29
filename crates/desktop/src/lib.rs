//! What the desktop app does, without a window: the screens (`apps/desktop/ui`) make one
//! call, `Desktop::call`, with a command name and JSON, and the Tauri shell
//! (`apps/desktop/shell`) passes it on. Everything goes through `SharelyClient`, the same
//! facade the phone apps use.
//!
//! Ids and keys are lower-case hex in JSON. Every call blocks, some for as long as a
//! transfer takes, so callers run each on a thread of its own.

mod args;
mod background;
mod commands;
pub mod crash;
pub mod firewall;
mod internet;
mod json;
mod settings;
mod social;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use sharely_ffi::{KeyStore, SharelyClient, SharelyError, TransferProgress, TransferWatch};

use settings::Settings;

/// Why a command failed: `kind` for the screens to act on, `message` for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: &'static str,
    pub message: String,
}

impl Failure {
    fn new(message: impl Into<String>) -> Self {
        Self {
            kind: "failed",
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({ "kind": self.kind, "message": self.message })
    }
}

impl From<SharelyError> for Failure {
    fn from(error: SharelyError) -> Self {
        let kind = match &error {
            SharelyError::Network(_) => "network",
            SharelyError::LimitReached(_) => "limit",
            SharelyError::Cancelled(_) => "cancelled",
            SharelyError::Operation(_) | SharelyError::StaleAccountChain(_) => "failed",
        };
        Self {
            kind,
            message: error.to_string(),
        }
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::new(error.to_string())
    }
}

type Reply = Result<Value, Failure>;

/// A receive or internet send in progress. The screen that started it chose its key, to
/// follow and cancel it while the call that moves the file has not returned.
struct Transfer {
    watch: Arc<TransferWatch>,
    progress: Arc<Mutex<Option<TransferProgress>>>,
}

pub struct Desktop {
    client: Arc<SharelyClient>,
    /// A transfer keeps its client busy from start to end, and a nearby receive while
    /// it waits for a sender too. These two, on the same database, do that work, so the
    /// screens can go on using `client`.
    transfer_client: Arc<SharelyClient>,
    nearby_client: Arc<SharelyClient>,
    data: PathBuf,
    settings: Mutex<Settings>,
    transfers: Mutex<HashMap<String, Transfer>>,
    /// Mailbox shares being downloaded.
    arriving: Mutex<HashSet<Vec<u8>>>,
    news: Mutex<background::News>,
    news_came: Condvar,
    stopped: AtomicBool,
    /// Calls that move a file, running now.
    moving: AtomicU32,
    /// The background nearby receive, so `stop` can wait until it has let go of the
    /// port nearby senders look for.
    nearby_worker: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Nearby receives the user asked for. While there are any, the background one waits.
    manual: AtomicU32,
    /// Held by the one nearby receive that listens.
    nearby_turn: Mutex<()>,
    /// Held by the one internet transfer there can be.
    internet_turn: Mutex<()>,
    /// Devices waiting for a yes to send over the internet.
    requests: Mutex<Vec<internet::Request>>,
    directory_turn: Mutex<()>,
    /// How each chosen directory's last sync went, by folder id.
    directory_states: Mutex<HashMap<String, Value>>,
}

impl Desktop {
    /// Open the app's data in `data`, making it on first use. Received files go to
    /// `downloads`. `keystore` protects the device's key.
    pub fn open(
        data: &Path,
        downloads: &Path,
        device_name: &str,
        keystore: Arc<dyn KeyStore>,
    ) -> Result<Self, Failure> {
        std::fs::create_dir_all(data)?;
        // Notes and chats are in it, and other users of the computer can read a new folder.
        #[cfg(unix)]
        std::fs::set_permissions(data, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        let settings = Settings::load(&data.join("settings.json"), downloads)?;
        let open = || {
            SharelyClient::with_keystore(
                text_path(&data.join("sharely.sqlite")),
                device_name.to_owned(),
                keystore.clone(),
            )
        };
        let app = Self {
            client: open()?,
            transfer_client: open()?,
            nearby_client: open()?,
            data: data.to_owned(),
            settings: Mutex::new(settings),
            transfers: Mutex::default(),
            arriving: Mutex::default(),
            news: Mutex::default(),
            news_came: Condvar::new(),
            stopped: AtomicBool::new(false),
            moving: AtomicU32::new(0),
            nearby_worker: Mutex::default(),
            manual: AtomicU32::new(0),
            nearby_turn: Mutex::default(),
            internet_turn: Mutex::default(),
            requests: Mutex::default(),
            directory_turn: Mutex::default(),
            directory_states: Mutex::default(),
        };
        let server = app.settings().server_url.clone();
        if let Some(url) = server {
            // A server that is no longer acceptable is shown as an error when used.
            let _ = app.connect(&url);
        }
        Ok(app)
    }

    /// The nearby client never talks to the server.
    fn connect(&self, url: &str) -> Result<(), Failure> {
        self.client.connect_server(url.to_owned())?;
        self.transfer_client.connect_server(url.to_owned())?;
        Ok(())
    }

    /// Whether there is work to go on with after the window is closed.
    pub fn works_unattended(&self) -> bool {
        let settings = self.settings();
        settings.background || !settings.directories.is_empty()
    }

    /// Do what the screens ask. See `commands` for the names.
    pub fn call(&self, command: &str, args: &Value) -> Reply {
        if !commands::MOVING.contains(&command) {
            return commands::run(self, command, args);
        }
        self.moving.fetch_add(1, Ordering::AcqRel);
        let reply = commands::run(self, command, args);
        self.moving.fetch_sub(1, Ordering::AcqRel);
        reply
    }

    /// Whether quitting now would cut a transfer short.
    pub fn busy(&self) -> bool {
        self.moving.load(Ordering::Acquire) > 0
            || self.directory_turn.try_lock().is_err()
            || lock(&self.transfers)
                .values()
                .any(|transfer| lock(&transfer.progress).is_some())
    }

    /// Whether `path` is a file this app received, which the shell may show in the
    /// file manager.
    pub fn may_reveal(&self, path: &Path) -> bool {
        let folder = self.settings().downloads.canonicalize();
        matches!((path.canonicalize(), folder), (Ok(path), Ok(folder)) if path.starts_with(&folder))
    }

    fn settings(&self) -> MutexGuard<'_, Settings> {
        lock(&self.settings)
    }

    /// A folder of the app's own, made if needed.
    fn folder(&self, name: &str) -> Result<String, Failure> {
        let folder = self.data.join(name);
        std::fs::create_dir_all(&folder)?;
        Ok(text_path(&folder))
    }

    fn downloads(&self) -> Result<String, Failure> {
        let folder = self.settings().downloads.clone();
        std::fs::create_dir_all(&folder)?;
        Ok(text_path(&folder))
    }
}

/// A panic elsewhere does not make plain values unusable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// What to call this device, until the user's other devices show it by that name.
pub fn computer_name() -> String {
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok());
    #[cfg(not(any(windows, target_os = "macos")))]
    let name = std::fs::read_to_string("/etc/hostname").ok();
    let name = name.as_deref().map_or("", str::trim);
    if name.is_empty() { "Computer" } else { name }.to_owned()
}

/// This system's key store for `Desktop::open`.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub struct SystemKeyStore;

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
impl KeyStore for SystemKeyStore {
    fn seal(&self, plaintext: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
        #[cfg(windows)]
        let sealed = keystore::dpapi::seal(&plaintext);
        #[cfg(target_os = "macos")]
        let sealed = keystore::keychain::seal(&plaintext);
        #[cfg(target_os = "linux")]
        let sealed = keystore::keyring::seal(&plaintext);
        sealed.map_err(|error| SharelyError::Operation(format!("{error:#}")))
    }

    fn unseal(&self, sealed: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
        #[cfg(windows)]
        let seed = keystore::dpapi::unseal(&sealed);
        #[cfg(target_os = "macos")]
        let seed = keystore::keychain::unseal(&sealed);
        #[cfg(target_os = "linux")]
        let seed = keystore::keyring::unseal(&sealed);
        seed.map(|seed| seed.to_vec())
            .map_err(|error| SharelyError::Operation(format!("{error:#}")))
    }
}
