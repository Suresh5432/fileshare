//! Clipboard sync between a user's own devices (spec: sync documents, WP-16).
//!
//! A clipboard item is a one-chunk share of kind `Clipboard`: a fresh content key
//! encrypts the item, the key is wrapped to each of the account's other active
//! devices from its verified device chain, and the header is signed by the sending
//! device. It reuses the share envelope unchanged, so no new cryptography is
//! involved. Contacts never receive clipboard items: senders address only their own
//! chain, and receivers accept only senders active in it.
//!
//! The server stores the newest item per account for ten minutes and numbers items
//! with a sequence; devices keep the newest sequence they applied, so the last
//! writer by server order wins and stale or replayed items are ignored.

use anyhow::{Context, Result, ensure};
use crypto::chain::{DeviceSet, verify_chain, verify_extension};
use crypto::keys::{DeviceKeys, DevicePublicKeys};
use crypto::{decrypt_chunk, encrypt_chunk, random_key};
use proto::{
    ChainEntry, CipherId, ClipboardItem, ClipboardPayload, DeviceId, ShareHeader, ShareKind,
};
use zeroize::Zeroizing;

use crate::{ShareEngine, envelope, now};

/// Largest clipboard content, text or a small image (spec: up to 1 MB).
pub const MAX_CLIP_BYTES: usize = 1024 * 1024;
/// How long an item stays deliverable (spec: TTL 10 min).
pub const CLIP_TTL_SECONDS: u64 = 10 * 60;
/// Device clocks are not trusted; an item's own expiry is enforced with this much
/// leeway, while the server enforces the real TTL with its own clock.
pub const OFFLINE_LEEWAY_SECONDS: u64 = 24 * 60 * 60;
const MAX_MIME_LEN: usize = 255;
const ENABLED: &str = "clipboard.enabled";
const LAST_SEQ: &str = "clipboard.last_seq";

/// A clipboard item received from another of the user's devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    pub mime: String,
    pub data: Zeroizing<Vec<u8>>,
    pub sender: DeviceId,
    pub created_at: u64,
    pub seq: u64,
}

/// The item came from a device this one does not know as the account's. The cached
/// chain may be out of date: refresh it with `set_own_chain` and offer the item again.
#[derive(Debug)]
pub struct UnknownSender;

impl std::fmt::Display for UnknownSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("clipboard item is not from an active device of this account")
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
        self.store.save_device_chain(&set.user_id, chain)?;
        self.store.set_identity_user_id(&set.user_id)?;
        Ok(set)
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

    /// The user's clipboard sync setting. Off until the user turns it on.
    pub fn clipboard_sync_enabled(&self) -> Result<bool> {
        Ok(self.store.setting(ENABLED)?.as_deref() == Some("true"))
    }

    pub fn set_clipboard_sync(&self, enabled: bool) -> Result<()> {
        self.store
            .set_setting(ENABLED, if enabled { "true" } else { "false" })
    }

    /// Sequence of the newest item applied; ask the server for items after it.
    pub fn clipboard_last_seq(&self) -> Result<u64> {
        Ok(match self.store.setting(LAST_SEQ)? {
            Some(value) => value.parse().context("stored clipboard sequence")?,
            None => 0,
        })
    }

    /// Encrypt a copied item for the account's other devices. Returns the encoded
    /// `ClipboardItem` to post to the server.
    pub fn seal_clip(&self, me: &DeviceKeys, mime: &str, data: &[u8]) -> Result<Vec<u8>> {
        ensure!(
            self.clipboard_sync_enabled()?,
            "clipboard sync is turned off"
        );
        ensure!(
            data.len() <= MAX_CLIP_BYTES,
            "clipboard item is larger than 1 MB"
        );
        check_mime(mime)?;
        let set = self
            .own_devices()?
            .context("this device has not joined an account")?;
        let my_id = me.public().device_id();
        ensure!(set.is_active(&my_id), "this device has been revoked");
        let recipients: Vec<DevicePublicKeys> = set
            .active
            .keys()
            .filter(|device_id| **device_id != my_id)
            .filter_map(|device_id| set.public_keys(device_id))
            .collect();
        ensure!(
            !recipients.is_empty(),
            "the account has no other devices to sync with"
        );

        let payload = Zeroizing::new(proto::encode(&ClipboardPayload {
            mime: mime.to_owned(),
            data: data.to_vec(),
        })?);
        let key = Zeroizing::new(random_key());
        let mut id = [0u8; 16];
        id.copy_from_slice(&random_key()[..16]);
        let (ciphertext, _) =
            encrypt_chunk(&key, &id, 0, true, &payload).map_err(anyhow::Error::msg)?;
        let created_at = now();
        let mut header = ShareHeader {
            id,
            kind: ShareKind::Clipboard,
            manifest: String::new(),
            cipher: CipherId::ChaCha20Poly1305,
            chunk_size: u32::try_from(payload.len())?,
            chunk_count: 1,
            sender: my_id,
            recipients: Vec::new(),
            created_at,
            expires_at: created_at + CLIP_TTL_SECONDS,
            signature: Vec::new(),
        };
        envelope::seal_header(&mut header, me, &recipients, &key)?;
        Ok(proto::encode(&ClipboardItem { header, ciphertext })?)
    }

    /// Apply an item the server delivered with sequence `seq`. Returns `None` when
    /// sync is off or a newer item was already applied. A bad item is skipped (its
    /// sequence is recorded) and reported as an error, except `UnknownSender`, which
    /// is left unrecorded so the item can be retried after a chain refresh.
    pub fn accept_clip(&self, me: &DeviceKeys, seq: u64, item: &[u8]) -> Result<Option<Clip>> {
        if !self.clipboard_sync_enabled()? || seq <= self.clipboard_last_seq()? {
            return Ok(None);
        }
        match self.open_clip(me, seq, item) {
            Err(error) if error.is::<UnknownSender>() => Err(error),
            result => {
                self.store.set_setting(LAST_SEQ, &seq.to_string())?;
                result.map(Some)
            }
        }
    }

    fn open_clip(&self, me: &DeviceKeys, seq: u64, item: &[u8]) -> Result<Clip> {
        let ClipboardItem { header, ciphertext } =
            proto::decode(item).context("invalid clipboard item")?;
        ensure!(
            header.kind == ShareKind::Clipboard
                && header.chunk_count == 1
                && header.cipher == CipherId::ChaCha20Poly1305,
            "not a clipboard item"
        );
        ensure!(
            now() <= header.expires_at.saturating_add(OFFLINE_LEEWAY_SECONDS)
                && header.expires_at <= header.created_at + CLIP_TTL_SECONDS,
            "clipboard item has expired"
        );
        let set = self
            .own_devices()?
            .context("this device has not joined an account")?;
        ensure!(
            header.sender != me.public().device_id(),
            "clipboard item was sent by this device"
        );
        let sender = set.public_keys(&header.sender).ok_or(UnknownSender)?;
        let key = envelope::open_header(&header, me, &sender)?;
        let payload = decrypt_chunk(&key, &header.id, 0, true, &ciphertext)
            .map_err(|_| anyhow::anyhow!("clipboard item could not be decrypted"))?;
        let ClipboardPayload { mime, data } =
            proto::decode(&payload).context("invalid clipboard payload")?;
        let data = Zeroizing::new(data);
        ensure!(data.len() <= MAX_CLIP_BYTES, "clipboard item is too large");
        check_mime(&mime)?;
        Ok(Clip {
            mime,
            data,
            sender: header.sender,
            created_at: header.created_at,
            seq,
        })
    }
}

fn check_mime(mime: &str) -> Result<()> {
    ensure!(
        !mime.is_empty()
            && mime.len() <= MAX_MIME_LEN
            && mime.contains('/')
            && mime.bytes().all(|byte| byte.is_ascii_graphic()),
        "invalid clipboard type"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ShareEngine;
    use crypto::chain::{append, device_record, genesis, possession_proof};
    use proto::ChainOp;

    struct Device {
        engine: ShareEngine,
        keys: DeviceKeys,
        _dir: TempDir,
    }

    struct TempDir(std::path::PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn device(name: &str) -> Device {
        let dir = std::env::temp_dir().join(format!(
            "sharely-clip-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let engine = ShareEngine::open(dir.join("db.sqlite")).unwrap();
        let local = engine
            .load_or_create_identity(
                name,
                |seed| Ok(seed.to_vec()),
                |sealed| Ok(Zeroizing::new(sealed.to_vec())),
            )
            .unwrap();
        engine.set_clipboard_sync(true).unwrap();
        Device {
            engine,
            keys: local.keys,
            _dir: TempDir(dir),
        }
    }

    fn add(chain: &mut Vec<ChainEntry>, signer: &DeviceKeys, new: &DeviceKeys, name: &str) {
        let record = device_record(new, name);
        let user_id = verify_chain(chain).unwrap().user_id;
        let possession = possession_proof(new, &user_id, &record).unwrap();
        let op = ChainOp::Add {
            device: record,
            possession,
        };
        let entry = append(chain, signer, op, 1).unwrap();
        chain.push(entry);
    }

    #[test]
    fn own_devices_exchange_clips_and_the_newest_wins() {
        let (laptop, phone, tablet) = (device("laptop"), device("phone"), device("tablet"));
        let mut chain = vec![genesis(&laptop.keys, "laptop", 1).unwrap()];
        add(&mut chain, &laptop.keys, &phone.keys, "phone");
        add(&mut chain, &laptop.keys, &tablet.keys, "tablet");
        for device in [&laptop, &phone, &tablet] {
            device.engine.set_own_chain(&device.keys, &chain).unwrap();
        }

        let first = laptop
            .engine
            .seal_clip(&laptop.keys, "text/plain", b"hello")
            .unwrap();
        let second = phone
            .engine
            .seal_clip(&phone.keys, "text/plain", b"newer")
            .unwrap();
        let clip = tablet
            .engine
            .accept_clip(&tablet.keys, 1, &first)
            .unwrap()
            .unwrap();
        assert_eq!(
            (clip.mime.as_str(), clip.data.as_slice()),
            ("text/plain", &b"hello"[..])
        );
        assert_eq!(clip.sender, laptop.keys.public().device_id());
        let clip = tablet
            .engine
            .accept_clip(&tablet.keys, 2, &second)
            .unwrap()
            .unwrap();
        assert_eq!(clip.data.as_slice(), b"newer");
        // Replays and items older than the newest applied are ignored.
        assert!(
            tablet
                .engine
                .accept_clip(&tablet.keys, 1, &first)
                .unwrap()
                .is_none()
        );
        assert!(
            tablet
                .engine
                .accept_clip(&tablet.keys, 2, &second)
                .unwrap()
                .is_none()
        );
        assert_eq!(tablet.engine.clipboard_last_seq().unwrap(), 2);
        // The sender is not a recipient of its own item.
        assert!(laptop.engine.accept_clip(&laptop.keys, 9, &first).is_err());
    }

    #[test]
    fn clips_stay_within_the_account() {
        let (laptop, phone, stranger) = (device("laptop2"), device("phone2"), device("stranger"));
        let mut chain = vec![genesis(&laptop.keys, "laptop", 1).unwrap()];
        add(&mut chain, &laptop.keys, &phone.keys, "phone");
        laptop.engine.set_own_chain(&laptop.keys, &chain).unwrap();
        phone.engine.set_own_chain(&phone.keys, &chain).unwrap();
        // A device outside the chain cannot join it, or read its items.
        assert!(
            stranger
                .engine
                .set_own_chain(&stranger.keys, &chain)
                .is_err()
        );
        let item = laptop
            .engine
            .seal_clip(&laptop.keys, "text/plain", b"secret")
            .unwrap();
        assert!(
            stranger
                .engine
                .accept_clip(&stranger.keys, 1, &item)
                .is_err()
        );

        // A stranger's own account cannot push items to the phone.
        let stranger_chain = vec![genesis(&stranger.keys, "stranger", 1).unwrap()];
        let mut joined = stranger_chain.clone();
        add(&mut joined, &stranger.keys, &phone.keys, "phone");
        stranger
            .engine
            .set_own_chain(&stranger.keys, &joined)
            .unwrap();
        let forged = stranger
            .engine
            .seal_clip(&stranger.keys, "text/plain", b"x")
            .unwrap();
        let error = phone
            .engine
            .accept_clip(&phone.keys, 5, &forged)
            .unwrap_err();
        assert!(error.is::<UnknownSender>());
        // Left unrecorded so a legitimate retry after a chain refresh still works.
        assert_eq!(phone.engine.clipboard_last_seq().unwrap(), 0);
        // Nor can the phone be moved to another account's chain.
        assert!(phone.engine.set_own_chain(&phone.keys, &joined).is_err());
    }

    #[test]
    fn tampering_limits_and_the_setting_are_enforced() {
        let (laptop, phone) = (device("laptop3"), device("phone3"));
        let mut chain = vec![genesis(&laptop.keys, "laptop", 1).unwrap()];
        add(&mut chain, &laptop.keys, &phone.keys, "phone");
        laptop.engine.set_own_chain(&laptop.keys, &chain).unwrap();
        phone.engine.set_own_chain(&phone.keys, &chain).unwrap();

        let item = laptop
            .engine
            .seal_clip(&laptop.keys, "text/plain", b"abc")
            .unwrap();
        let mut tampered: ClipboardItem = proto::decode(&item).unwrap();
        *tampered.ciphertext.last_mut().unwrap() ^= 1;
        let tampered = proto::encode(&tampered).unwrap();
        assert!(phone.engine.accept_clip(&phone.keys, 1, &tampered).is_err());
        // The bad item is skipped, not retried forever.
        assert_eq!(phone.engine.clipboard_last_seq().unwrap(), 1);

        let mut longer: ClipboardItem = proto::decode(&item).unwrap();
        longer.header.expires_at += 3600;
        let longer = proto::encode(&longer).unwrap();
        assert!(phone.engine.accept_clip(&phone.keys, 2, &longer).is_err());

        assert!(
            laptop
                .engine
                .seal_clip(&laptop.keys, "text/plain", &vec![0; MAX_CLIP_BYTES + 1])
                .is_err()
        );
        assert!(
            laptop
                .engine
                .seal_clip(&laptop.keys, "bad type", b"x")
                .is_err()
        );
        assert!(
            laptop
                .engine
                .seal_clip(&laptop.keys, "image/png", &vec![1; MAX_CLIP_BYTES])
                .is_ok()
        );

        phone.engine.set_clipboard_sync(false).unwrap();
        let item = laptop
            .engine
            .seal_clip(&laptop.keys, "text/plain", b"abc")
            .unwrap();
        assert!(
            phone
                .engine
                .accept_clip(&phone.keys, 3, &item)
                .unwrap()
                .is_none()
        );
        laptop.engine.set_clipboard_sync(false).unwrap();
        assert!(
            laptop
                .engine
                .seal_clip(&laptop.keys, "text/plain", b"abc")
                .is_err()
        );
    }
}
