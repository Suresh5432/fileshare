//! The app's own settings, in a JSON file beside its database.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{Failure, text_path};

pub(crate) struct Settings {
    file: PathBuf,
    pub server_url: Option<String>,
    /// Nearby receives accept only the account's devices and contacts.
    pub known_only: bool,
    pub downloads: PathBuf,
    /// Receive from own devices and contacts without being asked to.
    pub background: bool,
    /// Keep a report when the app fails, and send it to the account's server.
    pub crash_reports: bool,
    /// Directories kept in line with synced folders, by folder id.
    pub directories: BTreeMap<String, PathBuf>,
}

impl Settings {
    pub fn load(file: &Path, downloads: &Path) -> Result<Self, Failure> {
        let stored = match std::fs::read(file) {
            // A damaged file loses only these settings, not the account.
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Value::Null,
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            file: file.to_owned(),
            server_url: stored["serverUrl"].as_str().map(str::to_owned),
            known_only: stored["knownOnly"].as_bool().unwrap_or(true),
            downloads: stored["downloads"]
                .as_str()
                .map_or_else(|| downloads.to_owned(), PathBuf::from),
            background: stored["background"].as_bool().unwrap_or(false),
            crash_reports: stored["crashReports"].as_bool().unwrap_or(false),
            directories: stored["directories"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(id, path)| Some((id.clone(), PathBuf::from(path.as_str()?))))
                .collect(),
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "serverUrl": self.server_url,
            "knownOnly": self.known_only,
            "downloads": text_path(&self.downloads),
            "background": self.background,
            "crashReports": self.crash_reports,
            "directories": self.directories.iter()
                .map(|(id, path)| (id.clone(), text_path(path).into()))
                .collect::<serde_json::Map<String, Value>>(),
        })
    }

    /// Written whole beside the old file and then moved over it, so a crash leaves
    /// one or the other.
    pub fn save(&self) -> Result<(), Failure> {
        let fresh = self.file.with_extension("json.new");
        std::fs::write(&fresh, self.to_json().to_string())?;
        std::fs::rename(&fresh, &self.file)?;
        Ok(())
    }
}
