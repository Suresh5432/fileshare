//! Contacts: the people and devices this device sends to, and how far to trust them.
//!
//! A contact is either one device (from a QR code, a typed public key, or the first
//! transfer with it) or an account, whose devices come from its verified device chain.
//! Account contacts are updated only with chains that extend the cached one, so a
//! server or peer cannot add a device to someone's account or undo a revocation.

use anyhow::{Context, Result, bail, ensure};
use crypto::chain::{DeviceSet, verify_chain, verify_extension};
use proto::{ChainEntry, DeviceId, DeviceRecord};

use crate::envelope::{self, TrustPolicy};
use crate::{Contact, ContactDevice, ContactId, LocalDevice, ShareEngine, Verification, now};

const MAX_NAME_LEN: usize = 128;

fn clean_name(name: &str) -> Result<String> {
    let name = name.trim();
    ensure!(!name.is_empty(), "contact name is empty");
    ensure!(
        name.chars().count() <= MAX_NAME_LEN,
        "contact name is too long"
    );
    Ok(name.to_owned())
}

fn account_contact_id(user_id: &[u8; 32]) -> ContactId {
    user_id[..16].try_into().expect("16 of 32 bytes")
}

fn devices_from(set: &DeviceSet) -> Vec<ContactDevice> {
    let active = set.active.values().map(|record| ContactDevice {
        record: record.clone(),
        revoked: false,
    });
    let revoked = set.revoked.values().map(|record| ContactDevice {
        record: record.clone(),
        revoked: true,
    });
    active.chain(revoked).collect()
}

impl ShareEngine {
    /// Add a single device as a contact. Its id is the device id, so adding the same
    /// device twice updates the existing contact instead of duplicating it.
    pub fn add_device_contact(
        &self,
        name: &str,
        device: DeviceRecord,
        verification: Verification,
    ) -> Result<Contact> {
        envelope::public_keys(&device).context("device record is inconsistent")?;
        let id = device.device_id;
        if let Some(owner) = self.store.contact_for_device(&id)?
            && owner != id
        {
            bail!("this device already belongs to another contact");
        }
        let existing = self.store.load_contact(&id)?;
        if let Some(existing) = &existing {
            ensure!(
                existing.devices.first().map(|d| &d.record.signing_public)
                    == Some(&device.signing_public),
                "contact keys changed"
            );
        }
        let contact = Contact {
            id,
            name: clean_name(name)?,
            user_id: None,
            verification: strongest(existing.as_ref().map(|c| c.verification), verification),
            added_at: existing.as_ref().map_or_else(now, |c| c.added_at),
            devices: vec![ContactDevice {
                record: device,
                revoked: false,
            }],
        };
        self.store.save_contact(&contact)?;
        Ok(contact)
    }

    /// Add an account as a contact from its device chain.
    pub fn add_account_contact(
        &self,
        name: &str,
        chain: &[ChainEntry],
        verification: Verification,
    ) -> Result<Contact> {
        let set = verify_chain(chain).map_err(|error| anyhow::anyhow!("invalid chain: {error}"))?;
        let id = account_contact_id(&set.user_id);
        ensure!(
            self.store.load_contact(&id)?.is_none(),
            "this account is already a contact; update its chain instead"
        );
        for device_id in set.active.keys().chain(set.revoked.keys()) {
            ensure!(
                self.store.contact_for_device(device_id)?.is_none(),
                "a device of this account already belongs to another contact"
            );
        }
        let contact = Contact {
            id,
            name: clean_name(name)?,
            user_id: Some(set.user_id),
            verification,
            added_at: now(),
            devices: devices_from(&set),
        };
        self.store.save_device_chain(&set.user_id, chain)?;
        self.store.save_contact(&contact)?;
        Ok(contact)
    }

    /// Replace an account contact's chain with a newer one. Refused unless `chain`
    /// extends the cached chain, so devices can be added and revoked but a revoke
    /// cannot be undone.
    pub fn update_account_contact(&self, id: &ContactId, chain: &[ChainEntry]) -> Result<Contact> {
        let mut contact = self.contact(id)?;
        let user_id = contact
            .user_id
            .context("contact is a single device, not an account")?;
        let cached = self.store.load_device_chain(&user_id)?;
        let set = verify_extension(&cached, chain)
            .map_err(|error| anyhow::anyhow!("chain does not extend the known chain: {error}"))?;
        ensure!(set.user_id == user_id, "chain belongs to another account");
        for device_id in set.active.keys() {
            if let Some(owner) = self.store.contact_for_device(device_id)? {
                ensure!(
                    owner == *id,
                    "a new device of this account already belongs to another contact"
                );
            }
        }
        contact.devices = devices_from(&set);
        self.store.save_device_chain(&user_id, chain)?;
        self.store.save_contact(&contact)?;
        Ok(contact)
    }

    /// Record that the user confirmed a contact's keys, for example by comparing
    /// fingerprints. Verification only ever goes up.
    pub fn mark_contact_verified(
        &self,
        id: &ContactId,
        verification: Verification,
    ) -> Result<Contact> {
        let mut contact = self.contact(id)?;
        contact.verification = strongest(Some(contact.verification), verification);
        self.store.save_contact(&contact)?;
        Ok(contact)
    }

    pub fn rename_contact(&self, id: &ContactId, name: &str) -> Result<Contact> {
        let mut contact = self.contact(id)?;
        contact.name = clean_name(name)?;
        self.store.save_contact(&contact)?;
        Ok(contact)
    }

    /// Verify an account's chain, which must extend the one known from last time, and keep
    /// it. If the account is a contact, its devices are brought up to date too.
    pub fn pin_chain(&self, user_id: &[u8; 32], chain: &[ChainEntry]) -> Result<DeviceSet> {
        let cached = self.store.load_device_chain(user_id)?;
        let set = verify_extension(&cached, chain)
            .map_err(|error| anyhow::anyhow!("chain does not extend the known chain: {error}"))?;
        ensure!(set.user_id == *user_id, "chain belongs to another account");
        let id = account_contact_id(user_id);
        if self.store.load_contact(&id)?.is_some() {
            self.update_account_contact(&id, chain)?;
        } else {
            self.store.save_device_chain(user_id, chain)?;
        }
        Ok(set)
    }

    /// The devices of an account as `pin_chain` last saw them.
    pub fn pinned_devices(&self, user_id: &[u8; 32]) -> Result<Option<DeviceSet>> {
        let cached = self.store.load_device_chain(user_id)?;
        if cached.is_empty() {
            return Ok(None);
        }
        verify_chain(&cached)
            .map(Some)
            .map_err(|error| anyhow::anyhow!("stored chain is damaged: {error}"))
    }

    /// The contact an account is, if it is one.
    pub fn contact_for_account(&self, user_id: &[u8; 32]) -> Result<Option<Contact>> {
        self.store.load_contact(&account_contact_id(user_id))
    }

    pub fn contact(&self, id: &ContactId) -> Result<Contact> {
        self.store.load_contact(id)?.context("no such contact")
    }

    pub fn contacts(&self) -> Result<Vec<Contact>> {
        self.store.list_contacts()
    }

    pub fn remove_contact(&self, id: &ContactId) -> Result<bool> {
        self.store.delete_contact(id)
    }

    /// The contact a device belongs to, if any.
    pub fn contact_for_device(&self, device_id: &DeviceId) -> Result<Option<Contact>> {
        match self.store.contact_for_device(device_id)? {
            Some(id) => self.store.load_contact(&id),
            None => Ok(None),
        }
    }

    /// Transfers with this contact accept only its active devices.
    pub fn trust_for_contact(&self, id: &ContactId) -> Result<TrustPolicy> {
        let contact = self.contact(id)?;
        let devices = contact
            .devices
            .iter()
            .filter(|device| !device.revoked)
            .map(|device| envelope::public_keys(&device.record))
            .collect::<Result<Vec<_>>>()?;
        ensure!(!devices.is_empty(), "contact has no active devices");
        Ok(TrustPolicy::Known(devices))
    }

    /// Trust for a transfer with any known contact device. Revoked devices are left
    /// out.
    pub fn trust_for_all_contacts(&self) -> Result<TrustPolicy> {
        let mut devices = Vec::new();
        for contact in self.contacts()? {
            for device in contact.devices.iter().filter(|device| !device.revoked) {
                devices.push(envelope::public_keys(&device.record)?);
            }
        }
        Ok(TrustPolicy::Known(devices))
    }

    /// Trust for a nearby transfer with another device of this account.
    pub fn trust_for_own_devices(&self, me: &LocalDevice) -> Result<TrustPolicy> {
        let devices = self.own_other_devices(me)?;
        ensure!(!devices.is_empty(), "this account has no other devices");
        Ok(TrustPolicy::Known(devices))
    }

    /// Trust for receiving nearby from any device this one knows: the account's
    /// other active devices and every contact's active devices.
    pub fn trust_for_known_devices(&self, me: &LocalDevice) -> Result<TrustPolicy> {
        let mut devices = if self.own_devices()?.is_some() {
            self.own_other_devices(me)?
        } else {
            Vec::new()
        };
        if let TrustPolicy::Known(contacts) = self.trust_for_all_contacts()? {
            devices.extend(contacts);
        }
        Ok(TrustPolicy::Known(devices))
    }
}

fn rank(verification: Verification) -> u8 {
    match verification {
        Verification::FirstUse => 0,
        Verification::Fingerprint | Verification::Qr => 1,
    }
}

fn strongest(current: Option<Verification>, new: Verification) -> Verification {
    match current {
        Some(current) if rank(current) > rank(new) => current,
        _ => new,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OutboxState;
    use crypto::chain::{append, device_record, genesis, possession_proof};
    use crypto::keys::DeviceKeys;
    use proto::ChainOp;

    fn engine(name: &str) -> (ShareEngine, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "sharely-contacts-{name}-{}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        (ShareEngine::open(&path).unwrap(), path)
    }

    #[test]
    fn device_contacts_pin_keys_and_only_raise_verification() {
        let (engine, path) = engine("device");
        let keys = DeviceKeys::generate();
        let record = device_record(&keys, "Asha's phone");
        let contact = engine
            .add_device_contact(" Asha ", record.clone(), Verification::FirstUse)
            .unwrap();
        assert_eq!(contact.name, "Asha");
        assert_eq!(contact.id, record.device_id);

        // Re-adding with a stronger verification upgrades; a weaker one does not downgrade.
        let upgraded = engine
            .add_device_contact("Asha", record.clone(), Verification::Qr)
            .unwrap();
        assert_eq!(upgraded.verification, Verification::Qr);
        let kept = engine
            .add_device_contact("Asha", record.clone(), Verification::FirstUse)
            .unwrap();
        assert_eq!(kept.verification, Verification::Qr);
        assert_eq!(engine.contacts().unwrap().len(), 1);

        // A record whose keys do not match its id is refused.
        let mut forged = record.clone();
        forged.signing_public = DeviceKeys::generate().public().signing;
        assert!(
            engine
                .add_device_contact("Mallory", forged, Verification::Qr)
                .is_err()
        );
        assert!(
            engine
                .add_device_contact("", record, Verification::Qr)
                .is_err()
        );

        match engine.trust_for_contact(&contact.id).unwrap() {
            TrustPolicy::Known(devices) => assert_eq!(devices, vec![keys.public()]),
            TrustPolicy::FirstUse => panic!("contact trust must be Known"),
        }
        assert!(engine.remove_contact(&contact.id).unwrap());
        assert!(engine.trust_for_contact(&contact.id).is_err());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn account_contacts_follow_their_chain_and_refuse_rollback() {
        let (engine, path) = engine("account");
        let phone = DeviceKeys::generate();
        let laptop = DeviceKeys::generate();
        let mut chain = vec![genesis(&phone, "phone", 1).unwrap()];
        let user_id = verify_chain(&chain).unwrap().user_id;
        let contact = engine
            .add_account_contact("Ben", &chain, Verification::Fingerprint)
            .unwrap();
        assert_eq!(contact.user_id, Some(user_id));
        assert!(
            engine
                .add_account_contact("Ben again", &chain, Verification::Qr)
                .is_err()
        );

        let device = device_record(&laptop, "laptop");
        let possession = possession_proof(&laptop, &user_id, &device).unwrap();
        chain.push(append(&chain, &phone, ChainOp::Add { device, possession }, 2).unwrap());
        let updated = engine.update_account_contact(&contact.id, &chain).unwrap();
        assert_eq!(updated.devices.iter().filter(|d| !d.revoked).count(), 2);

        let before_revoke = chain.clone();
        chain.push(
            append(
                &chain,
                &phone,
                ChainOp::Revoke {
                    device_id: laptop.public().device_id(),
                },
                3,
            )
            .unwrap(),
        );
        let revoked = engine.update_account_contact(&contact.id, &chain).unwrap();
        assert!(
            revoked
                .devices
                .iter()
                .any(|d| d.revoked && d.record.device_id == laptop.public().device_id())
        );
        match engine.trust_for_contact(&contact.id).unwrap() {
            TrustPolicy::Known(devices) => assert_eq!(devices, vec![phone.public()]),
            TrustPolicy::FirstUse => panic!("contact trust must be Known"),
        }

        // Going back to the chain from before the revoke is refused.
        assert!(
            engine
                .update_account_contact(&contact.id, &before_revoke)
                .is_err()
        );
        // So is a chain for a different account.
        let other = vec![genesis(&DeviceKeys::generate(), "x", 1).unwrap()];
        assert!(engine.update_account_contact(&contact.id, &other).is_err());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn outbox_state_is_exposed_per_recipient() {
        let (engine, path) = engine("views");
        let keys = DeviceKeys::generate();
        let record = device_record(&keys, "phone");
        let contact = engine
            .add_device_contact("Asha", record.clone(), Verification::Qr)
            .unwrap();
        engine
            .store
            .apply_outbox_event(
                &[4; 16],
                &record.device_id,
                store::OutboxEvent::Connect,
                None,
            )
            .unwrap();
        let views = engine.recipient_statuses(&[4; 16]).unwrap();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].status.state, OutboxState::Connecting);
        assert_eq!(views[0].contact.as_ref().map(|c| c.id), Some(contact.id));
        let _ = std::fs::remove_file(path);
    }
}
