//! The account's profile: its picture, and what it sent and received (ADR 0016).

use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize, uniffi::Record)]
pub struct ProfileTotals {
    pub files: u64,
    pub size_bytes: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Deserialize, uniffi::Record)]
pub struct ProfileInfo {
    pub username: Option<String>,
    #[serde(rename = "contact")]
    pub email: Option<String>,
    /// The number of the picture they chose, from 0 to 39.
    pub avatar: Option<u16>,
    /// Seconds since 1970.
    pub created_at: i64,
    pub sent: ProfileTotals,
    pub received: ProfileTotals,
}

/// A finished transfer of any of the account's devices. The server knows neither the file
/// nor the other person.
#[derive(Debug, Deserialize, uniffi::Record)]
pub struct AccountTransfer {
    pub id: i64,
    /// "sent" or "received".
    pub direction: String,
    pub size_bytes: u64,
    pub duration_ms: u64,
    /// Seconds since 1970.
    pub finished_at: i64,
}

#[derive(Debug, Deserialize, uniffi::Record)]
pub struct AccountHistory {
    /// Newest first.
    pub transfers: Vec<AccountTransfer>,
    /// Whether there are older ones: ask for those before the last one's id.
    pub more: bool,
}

#[uniffi::export]
impl SharelyClient {
    pub fn profile(&self) -> Result<ProfileInfo, SharelyError> {
        let profile: ProfileInfo = self.api("GET", "/v1/profile", None)?;
        self.keep_my_name(profile.username.as_deref());
        Ok(profile)
    }

    /// Choose a picture, or none. Friends, groups and people nearby see it.
    pub fn set_avatar(&self, avatar: Option<u16>) -> Result<(), SharelyError> {
        self.api("PUT", "/v1/profile", Some(json!({ "avatar": avatar })))
    }

    /// What all devices of the account sent and received, a page at a time.
    pub fn account_history(&self, before: Option<i64>) -> Result<AccountHistory, SharelyError> {
        let path = match before {
            Some(before) => format!("/v1/profile/history?before={before}"),
            None => "/v1/profile/history".into(),
        };
        self.api("GET", &path, None)
    }

    /// Clear the totals and the list of transfers that the server keeps for the account.
    pub fn clear_profile_history(&self) -> Result<(), SharelyError> {
        self.api("DELETE", "/v1/profile/history", None)
    }
}

impl SharelyClient {
    /// A request to the server as this device.
    pub(crate) fn api<T: serde::de::DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<T, SharelyError> {
        self.check_not_parked()?;
        self.server()?
            .authorized(&self.device.keys, method, path, body)
            .map_err(network_error)
    }

    /// Count a finished transfer in the profile: its direction, size and time, nothing else.
    /// Nobody waits for it, and it does not matter if it fails.
    pub(crate) fn count_transfer(&self, sent: bool, size: u64, took: Duration) {
        let (Ok(server), Ok(_)) = (self.server(), self.own_user_id()) else {
            return;
        };
        let Ok(keys) = crypto::keys::DeviceKeys::from_seed(self.device.keys.to_seed().as_slice())
        else {
            return;
        };
        if size == 0 {
            return;
        }
        std::thread::spawn(move || {
            let report = json!({
                "transfer_id": hex(&crypto::random_key()[..16]),
                "direction": if sent { "sent" } else { "received" },
                "size_bytes": size,
                "duration_ms": u64::try_from(took.as_millis()).unwrap_or(0),
            });
            let _ = server.authorized::<Value>(&keys, "POST", "/v1/profile/history", Some(report));
        });
    }
}
