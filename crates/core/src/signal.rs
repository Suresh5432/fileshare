//! Signals: short messages between devices, relayed by the server's signal queue
//! (`/v1/signals`), for example to set up a direct connection.
//!
//! The server stores a signal as it is and tells the recipient who sent it, but
//! it could lie about the sender or replay an old signal. So each signal names
//! its sender, recipient, kind and time and is signed with the sender's device
//! key; the recipient accepts it only from a device it already trusts (its own
//! account's or a contact's), addressed to itself and recent. Signals are not
//! encrypted: put nothing in one that the server must not read.

use anyhow::{Context, Result, ensure};
use crypto::keys::{DeviceKeys, DevicePublicKeys, SIGNATURE_LEN, SignContext};
use proto::{DeviceId, DeviceRecord, Signal, SignedSignal};

use crate::ShareEngine;

/// The largest signal body.
pub const MAX_SIGNAL_BODY: usize = 16 * 1024;
/// How old a signal may be when it arrives; older ones are dropped as stale or
/// replayed.
pub const MAX_SIGNAL_AGE_SECS: u64 = 15 * 60;
/// How far in the future a signal's time may be, for clocks that differ.
pub const MAX_SIGNAL_CLOCK_SKEW_SECS: u64 = 5 * 60;

/// Check a signal kind: 1 to 64 characters of `a-z`, `0-9`, `.`, `-` and `_`.
pub fn check_signal_kind(kind: &str) -> Result<()> {
    ensure!(
        !kind.is_empty() && kind.len() <= 64,
        "a signal kind is 1 to 64 characters"
    );
    ensure!(
        kind.bytes().all(|byte| byte.is_ascii_lowercase()
            || byte.is_ascii_digit()
            || b"._-".contains(&byte)),
        "a signal kind uses only a-z, 0-9, '.', '-' and '_'"
    );
    Ok(())
}

/// Sign a signal from `me` to `recipient`, encoded for the signal queue.
pub fn sign_signal(
    me: &DeviceKeys,
    recipient: &DeviceId,
    kind: &str,
    body: &[u8],
    now: u64,
) -> Result<Vec<u8>> {
    check_signal_kind(kind)?;
    ensure!(
        body.len() <= MAX_SIGNAL_BODY,
        "a signal body is at most {MAX_SIGNAL_BODY} bytes"
    );
    let signal = Signal {
        sender: me.public().device_id(),
        recipient: *recipient,
        kind: kind.to_owned(),
        body: body.to_vec(),
        sent_at: now,
    };
    let message = proto::encode(&signal).context("signal could not be encoded")?;
    let signature = me.sign(SignContext::Signal, &message).to_vec();
    proto::encode(&SignedSignal { signal, signature }).context("signal could not be encoded")
}

impl ShareEngine {
    /// Record an accepted signal; false if this device accepted it before. Kept
    /// in the database for as long as the signal would still pass as fresh, so
    /// a server replaying it cannot deliver it twice, even after a restart.
    pub fn first_sighting(&self, encoded: &[u8], sent_at: u64, now: u64) -> Result<bool> {
        self.store.remember_signal(
            blake3::hash(encoded).as_bytes(),
            sent_at,
            now.saturating_sub(MAX_SIGNAL_AGE_SECS),
        )
    }

    /// Check a signal the server delivered to `me`, which says `sender` sent it
    /// with this `kind`. Returns the sender's record and the signal, or an error
    /// if the sender is not a device this one trusts, the signature or addressing
    /// is wrong, or the signal is stale.
    pub fn open_signal(
        &self,
        me: &DeviceKeys,
        sender: &DeviceId,
        kind: &str,
        encoded: &[u8],
        now: u64,
    ) -> Result<(DeviceRecord, Signal)> {
        let signed: SignedSignal = proto::decode(encoded).context("malformed signal")?;
        let signal = signed.signal;
        ensure!(
            signal.recipient == me.public().device_id(),
            "signal is for another device"
        );
        ensure!(
            signal.sender == *sender && signal.kind == kind,
            "signal does not match what the server reported"
        );
        ensure!(
            signal.sent_at + MAX_SIGNAL_AGE_SECS >= now,
            "signal is stale"
        );
        ensure!(
            signal.sent_at <= now + MAX_SIGNAL_CLOCK_SKEW_SECS,
            "signal is from the future"
        );
        ensure!(
            signal.body.len() <= MAX_SIGNAL_BODY,
            "signal body is too large"
        );
        let record = self
            .known_device(sender)?
            .context("signal is from a device this one does not know")?;
        let keys = DevicePublicKeys {
            signing: record.signing_public,
            encryption: record.encryption_public,
        };
        let signature: [u8; SIGNATURE_LEN] = signed
            .signature
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("signature has the wrong length"))?;
        let message = proto::encode(&signal).context("signal could not be encoded")?;
        keys.verify(SignContext::Signal, &message, &signature)
            .map_err(|_| anyhow::anyhow!("signal signature is invalid"))?;
        Ok((record, signal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crypto::chain::{device_record, genesis};
    use store::Verification;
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
            std::env::temp_dir().join(format!("sharely-signal-{name}-{}", std::process::id()));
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

    const NOW: u64 = 1_800_000_000;

    #[test]
    fn only_fresh_signed_signals_from_known_devices_are_accepted() {
        let phone = device("phone");
        let friend = device("friend");
        let stranger = device("stranger");
        let phone_id = phone.keys.public().device_id();
        let friend_id = friend.keys.public().device_id();
        let stranger_id = stranger.keys.public().device_id();
        let chain = vec![genesis(&phone.keys, "phone", 1).unwrap()];
        phone.engine.set_own_chain(&phone.keys, &chain).unwrap();
        phone
            .engine
            .add_device_contact(
                "Friend",
                device_record(&friend.keys, "friend"),
                Verification::Qr,
            )
            .unwrap();

        // A contact's signal arrives with its body.
        let signal = sign_signal(&friend.keys, &phone_id, "iroh.ticket", b"hello", NOW).unwrap();
        let (sender, opened) = phone
            .engine
            .open_signal(&phone.keys, &friend_id, "iroh.ticket", &signal, NOW + 60)
            .unwrap();
        assert_eq!(sender.device_id, friend_id);
        assert_eq!(opened.body, b"hello");

        let open = |sender: &DeviceId, kind: &str, encoded: &[u8], now: u64| {
            phone
                .engine
                .open_signal(&phone.keys, sender, kind, encoded, now)
        };
        // The server cannot change who sent it, its kind or its body.
        assert!(open(&stranger_id, "iroh.ticket", &signal, NOW).is_err());
        assert!(open(&friend_id, "other", &signal, NOW).is_err());
        let mut tampered: SignedSignal = proto::decode(&signal).unwrap();
        tampered.signal.body = b"bye".to_vec();
        let tampered = proto::encode(&tampered).unwrap();
        assert!(open(&friend_id, "iroh.ticket", &tampered, NOW).is_err());
        assert!(open(&friend_id, "iroh.ticket", b"garbage", NOW).is_err());
        // Stale or future signals are dropped.
        assert!(
            open(
                &friend_id,
                "iroh.ticket",
                &signal,
                NOW + MAX_SIGNAL_AGE_SECS + 1
            )
            .is_err()
        );
        let early = sign_signal(&friend.keys, &phone_id, "iroh.ticket", b"x", NOW + 3600).unwrap();
        assert!(open(&friend_id, "iroh.ticket", &early, NOW).is_err());
        // A signal for another device, or from a device it does not know, is refused.
        let elsewhere = sign_signal(&friend.keys, &stranger_id, "iroh.ticket", b"x", NOW).unwrap();
        assert!(open(&friend_id, "iroh.ticket", &elsewhere, NOW).is_err());
        let unknown = sign_signal(&stranger.keys, &phone_id, "iroh.ticket", b"x", NOW).unwrap();
        assert!(open(&stranger_id, "iroh.ticket", &unknown, NOW).is_err());

        // Kinds and bodies are bounded when signing.
        assert!(sign_signal(&friend.keys, &phone_id, "", b"", NOW).is_err());
        assert!(sign_signal(&friend.keys, &phone_id, "Bad Kind", b"", NOW).is_err());
        let large = vec![0; MAX_SIGNAL_BODY + 1];
        assert!(sign_signal(&friend.keys, &phone_id, "ok", &large, NOW).is_err());
    }
}
