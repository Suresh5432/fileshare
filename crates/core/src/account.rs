//! This device's own account: its verified device chain, cached locally. Clipboard
//! items and synced documents are sealed to the chain's active devices and accepted
//! only from them.

use anyhow::{Result, ensure};
use crypto::chain::{DeviceSet, verify_chain, verify_extension};
use crypto::keys::DeviceKeys;
use proto::ChainEntry;

use crate::ShareEngine;

/// The item came from a device this one does not know as the account's. The cached
/// chain may be out of date: refresh it with `set_own_chain` and offer the item again.
#[derive(Debug)]
pub struct UnknownSender;

impl std::fmt::Display for UnknownSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("item is not from an active device of this account")
    }
}

impl std::error::Error for UnknownSender {}

impl ShareEngine {
    /// Record the device chain of the account this device belongs to. The first call
    /// accepts any valid chain listing this device; later calls must extend the cached
    /// chain, so a revoked device cannot be brought back by an older chain.
    pub fn set_own_chain(&self, me: &DeviceKeys, chain: &[ChainEntry]) -> Result<DeviceSet> {
        let known = self
            .store
            .load_identity()?
            .and_then(|identity| identity.user_id);
        let set = match known {
            Some(user_id) => {
                let cached = self.store.load_device_chain(&user_id)?;
                let set = verify_extension(&cached, chain).map_err(|error| {
                    anyhow::anyhow!("chain does not extend the known chain: {error}")
                })?;
                ensure!(set.user_id == user_id, "chain belongs to another account");
                set
            }
            None => {
                verify_chain(chain).map_err(|error| anyhow::anyhow!("invalid chain: {error}"))?
            }
        };
        let my_id = me.public().device_id();
        ensure!(
            set.public_keys(&my_id) == Some(me.public()),
            "this device is not an active device of the account"
        );
        ensure!(
            self.store.contact_for_device(&my_id)?.is_none(),
            "this device is saved as someone's contact"
        );
        let before = self.own_devices()?;
        self.store.save_device_chain(&set.user_id, chain)?;
        self.store.set_identity_user_id(&set.user_id)?;
        // Documents were sealed to the devices of the time: give new devices a
        // snapshot they can read.
        let gained = before.is_none_or(|before| {
            set.active
                .keys()
                .any(|device_id| !before.active.contains_key(device_id))
        });
        if gained {
            self.snapshot_all_documents(me, &set)?;
        }
        Ok(set)
    }

    /// The cached chain of this device's own account, if it has joined one. This is
    /// what the device uploads when it registers the account with a server.
    pub fn own_chain(&self) -> Result<Option<Vec<ChainEntry>>> {
        let Some(user_id) = self
            .store
            .load_identity()?
            .and_then(|identity| identity.user_id)
        else {
            return Ok(None);
        };
        let chain = self.store.load_device_chain(&user_id)?;
        Ok((!chain.is_empty()).then_some(chain))
    }

    /// The verified device set of this device's own account, if it has joined one.
    pub fn own_devices(&self) -> Result<Option<DeviceSet>> {
        let Some(user_id) = self
            .store
            .load_identity()?
            .and_then(|identity| identity.user_id)
        else {
            return Ok(None);
        };
        let chain = self.store.load_device_chain(&user_id)?;
        if chain.is_empty() {
            return Ok(None);
        }
        let set = verify_chain(&chain).map_err(|error| anyhow::anyhow!("stored chain: {error}"))?;
        Ok(Some(set))
    }
}
