//! This device's own account: its verified device chain, cached locally. Clipboard
//! items and synced documents are sealed to the chain's active devices and accepted
//! only from them.

use anyhow::{Context, Result, ensure};
use crypto::chain::{
    DeviceSet, append, device_record, possession_proof, verify_chain, verify_extension,
};
use crypto::keys::{DeviceKeys, DevicePublicKeys};
use proto::{ChainEntry, ChainOp, DeviceRecord};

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

const JOIN_PREFIX: &str = "sharely-join:";

/// A new device's request to join account `user_id`, as text to carry to a device
/// already in the account (shown as a QR code, or pasted). It holds only public
/// keys and the device's proof that it holds them for this account.
pub fn join_request(keys: &DeviceKeys, name: &str, user_id: &[u8; 32]) -> Result<String> {
    let device = device_record(keys, name);
    let possession =
        possession_proof(keys, user_id, &device).map_err(|error| anyhow::anyhow!("{error}"))?;
    let bytes = proto::encode(&(*user_id, device, possession))?;
    Ok(format!("{JOIN_PREFIX}{}", crate::link::base64url(&bytes)))
}

/// The device a join request is for, so the approving device can show its name
/// and fingerprint for the user to compare with the new device's screen.
pub fn read_join_request(request: &str) -> Result<([u8; 32], DeviceRecord, Vec<u8>)> {
    let text = request
        .trim()
        .strip_prefix(JOIN_PREFIX)
        .context("not a Sharely join request")?;
    let bytes = crate::link::from_base64url(text)?;
    proto::decode(&bytes).context("invalid join request")
}

/// Fingerprint of a device in a join request, as `envelope::fingerprint` shows it.
pub fn device_fingerprint(device: &DeviceRecord) -> String {
    crate::envelope::fingerprint(&DevicePublicKeys {
        signing: device.signing_public,
        encryption: device.encryption_public,
    })
}

const ACCOUNT_REGISTERED: &str = "account.registered";
const ACCOUNT_LEFT: &str = "account.left";

fn registration(user_id: &[u8], server_url: &str) -> String {
    let user: String = user_id.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{user} {server_url}")
}

impl ShareEngine {
    /// Extend this account's chain with the device in a join request. Returns the
    /// new chain without saving it: upload it to the server, then pass it to
    /// `set_own_chain`. Only approve a request whose fingerprint the user has
    /// compared with the new device's screen.
    pub fn approve_join(
        &self,
        me: &DeviceKeys,
        request: &str,
        now: u64,
    ) -> Result<(Vec<ChainEntry>, DeviceRecord)> {
        let (user_id, device, possession) = read_join_request(request)?;
        let mut chain = self
            .own_chain()?
            .context("this device has not joined an account")?;
        let set = verify_chain(&chain).map_err(|error| anyhow::anyhow!("stored chain: {error}"))?;
        ensure!(set.user_id == user_id, "the request is for another account");
        ensure!(
            !set.is_active(&device.device_id),
            "that device is already in the account"
        );
        let entry = append(
            &chain,
            me,
            ChainOp::Add {
                device: device.clone(),
                possession,
            },
            now,
        )
        .map_err(|error| anyhow::anyhow!("cannot add the device: {error}"))?;
        chain.push(entry);
        Ok((chain, device))
    }

    /// Remove a device from this account, for example a lost phone. Returns the
    /// new chain without saving it: upload it to the server, then pass it to
    /// `set_own_chain`. The device can no longer sign in, and nothing sealed after
    /// this reaches it; what it already received stays on it. This device cannot
    /// revoke itself, and the last device cannot be revoked.
    pub fn revoke_device(
        &self,
        me: &DeviceKeys,
        device_id: &proto::DeviceId,
        now: u64,
    ) -> Result<Vec<ChainEntry>> {
        ensure!(
            *device_id != me.public().device_id(),
            "revoke this device from another device of the account"
        );
        let mut chain = self
            .own_chain()?
            .context("this device has not joined an account")?;
        let set = verify_chain(&chain).map_err(|error| anyhow::anyhow!("stored chain: {error}"))?;
        ensure!(
            set.is_active(device_id),
            "that device is not an active device of the account"
        );
        let entry = append(
            &chain,
            me,
            ChainOp::Revoke {
                device_id: *device_id,
            },
            now,
        )
        .map_err(|error| anyhow::anyhow!("cannot revoke the device: {error}"))?;
        chain.push(entry);
        Ok(chain)
    }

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
        let gained = before.as_ref().is_none_or(|before| {
            set.active
                .keys()
                .any(|device_id| !before.active.contains_key(device_id))
        });
        let lost = before.as_ref().is_some_and(|before| {
            before
                .active
                .keys()
                .any(|device_id| !set.active.contains_key(device_id))
        });
        if lost {
            // Queued ops are sealed to a device that is gone, and the server refuses
            // them. Their changes are in the local copies, which the snapshots below
            // carry to the remaining devices only.
            for op in self.store.pending_sync_ops()? {
                self.store.remove_sync_op(op.id)?;
            }
        }
        // Documents were sealed to the devices of the time: give new devices a
        // snapshot they can read, and re-seal unsent changes after a revocation.
        if gained || lost {
            self.snapshot_all_documents(me, &set)?;
        }
        Ok(set)
    }

    /// Whether `chain`, fetched from the server, shows that this device was removed
    /// from its account: it must validly extend the cached chain (so only another
    /// device of the account can have signed the removal, not the server) and leave
    /// this device out. False if this device has no account or is still in it.
    pub fn removed_from_own_account(&self, me: &DeviceKeys, chain: &[ChainEntry]) -> Result<bool> {
        let Some(user_id) = self
            .store
            .load_identity()?
            .and_then(|identity| identity.user_id)
        else {
            return Ok(false);
        };
        let cached = self.store.load_device_chain(&user_id)?;
        let set = verify_extension(&cached, chain)
            .map_err(|error| anyhow::anyhow!("chain does not extend the known chain: {error}"))?;
        ensure!(set.user_id == user_id, "chain belongs to another account");
        Ok(!set.is_active(&me.public().device_id()))
    }

    /// Record that `server_url` holds this device's account (it registered,
    /// joined or fetched it there), so a later "account not found" from that
    /// server means the account was deleted, not that it was never uploaded or
    /// that the app now points at another server.
    pub fn mark_own_account_registered(&self, server_url: &str) -> Result<()> {
        if let Some(set) = self.own_devices()? {
            self.store
                .set_setting(ACCOUNT_REGISTERED, &registration(&set.user_id, server_url))?;
        }
        Ok(())
    }

    /// Whether `server_url` is known to have held this device's current account.
    pub fn own_account_registered(&self, server_url: &str) -> Result<bool> {
        let Some(set) = self.own_devices()? else {
            return Ok(false);
        };
        Ok(self.store.setting(ACCOUNT_REGISTERED)?.as_deref()
            == Some(registration(&set.user_id, server_url).as_str()))
    }

    /// Leave the account locally because the server says this device is no longer
    /// in it: `reason` is "deleted" or "removed", kept for `left_own_account`.
    /// Contacts, shares and documents stay on this device.
    pub fn leave_own_account(&self, reason: &str) -> Result<()> {
        self.forget_own_account()?;
        self.store.set_setting(ACCOUNT_LEFT, reason)
    }

    /// Why this device left its last account ("deleted" or "removed"), while it
    /// has no account. `None` once it has one again, or if it never left one.
    pub fn left_own_account(&self) -> Result<Option<String>> {
        if self.own_devices()?.is_some() {
            return Ok(None);
        }
        Ok(self
            .store
            .setting(ACCOUNT_LEFT)?
            .filter(|reason| !reason.is_empty()))
    }

    /// Stop reporting why this device left its last account.
    pub fn dismiss_left_own_account(&self) -> Result<()> {
        self.store.set_setting(ACCOUNT_LEFT, "")
    }

    /// Leave the account locally once the server has deleted it. Contacts, shares
    /// and documents stay on this device.
    pub fn forget_own_account(&self) -> Result<()> {
        if let Some(user_id) = self
            .store
            .load_identity()?
            .and_then(|identity| identity.user_id)
        {
            self.store.forget_account(&user_id)?;
        }
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crypto::chain::{append, device_record, genesis, possession_proof};
    use zeroize::Zeroizing;

    struct Device {
        engine: ShareEngine,
        keys: DeviceKeys,
        dir: std::path::PathBuf,
    }

    impl Drop for Device {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn device(name: &str) -> Device {
        let dir =
            std::env::temp_dir().join(format!("sharely-account-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let engine = ShareEngine::open(dir.join("db.sqlite")).unwrap();
        let keys = engine
            .load_or_create_identity(
                name,
                |seed| Ok(seed.to_vec()),
                |sealed| Ok(Zeroizing::new(sealed.to_vec())),
            )
            .unwrap()
            .keys;
        Device { engine, keys, dir }
    }

    #[test]
    fn a_device_leaves_only_on_a_signed_removal_or_a_known_server() {
        let phone = device("leave-phone");
        let tablet = device("leave-tablet");
        let mut chain = vec![genesis(&phone.keys, "phone", 1).unwrap()];
        let user_id = verify_chain(&chain).unwrap().user_id;
        let record = device_record(&tablet.keys, "tablet");
        let possession = possession_proof(&tablet.keys, &user_id, &record).unwrap();
        let op = ChainOp::Add {
            device: record,
            possession,
        };
        chain.push(append(&chain, &phone.keys, op, 2).unwrap());
        tablet.engine.set_own_chain(&tablet.keys, &chain).unwrap();

        // Registration is tied to one server: another URL proves nothing.
        assert!(
            !tablet
                .engine
                .own_account_registered("https://a.test")
                .unwrap()
        );
        tablet
            .engine
            .mark_own_account_registered("https://a.test")
            .unwrap();
        assert!(
            tablet
                .engine
                .own_account_registered("https://a.test")
                .unwrap()
        );
        assert!(
            !tablet
                .engine
                .own_account_registered("https://b.test")
                .unwrap()
        );

        // The current chain still lists the tablet.
        assert!(
            !tablet
                .engine
                .removed_from_own_account(&tablet.keys, &chain)
                .unwrap()
        );
        // A chain that drops the tablet without a signed revocation is refused.
        assert!(
            tablet
                .engine
                .removed_from_own_account(&tablet.keys, &chain[..1])
                .is_err()
        );
        // A revocation signed by the phone counts.
        let mut revoked = chain.clone();
        let op = ChainOp::Revoke {
            device_id: tablet.keys.public().device_id(),
        };
        revoked.push(append(&revoked, &phone.keys, op, 3).unwrap());
        assert!(
            tablet
                .engine
                .removed_from_own_account(&tablet.keys, &revoked)
                .unwrap()
        );

        tablet.engine.leave_own_account("removed").unwrap();
        assert!(tablet.engine.own_devices().unwrap().is_none());
        assert_eq!(
            tablet.engine.left_own_account().unwrap().as_deref(),
            Some("removed")
        );
        assert!(
            !tablet
                .engine
                .own_account_registered("https://a.test")
                .unwrap()
        );
        tablet.engine.dismiss_left_own_account().unwrap();
        assert_eq!(tablet.engine.left_own_account().unwrap(), None);
    }
}
