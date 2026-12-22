//! A new device's request to join an account, and the chain entries that approve it
//! or remove a device.

use anyhow::{Context, Result, ensure};
use crypto::chain::{append, device_record, possession_proof, verify_chain};
use crypto::keys::{DeviceKeys, DevicePublicKeys};
use proto::{ChainEntry, ChainOp, DeviceId, DeviceRecord};

const JOIN_PREFIX: &str = "sharely-join:";

/// A new device's request to join account `user_id`, as text to carry to a device
/// already in the account (shown as a QR code, or pasted). It holds only public
/// keys and the device's proof that it holds them for this account.
pub fn join_request(keys: &DeviceKeys, name: &str, user_id: &[u8; 32]) -> Result<String> {
    let device = device_record(keys, name);
    let possession =
        possession_proof(keys, user_id, &device).map_err(|error| anyhow::anyhow!("{error}"))?;
    let bytes = proto::encode(&(*user_id, device, possession))?;
    Ok(format!("{JOIN_PREFIX}{}", crate::base64::base64url(&bytes)))
}

/// The device a join request is for, so the approving device can show its name
/// and fingerprint for the user to compare with the new device's screen.
pub fn read_join_request(request: &str) -> Result<([u8; 32], DeviceRecord, Vec<u8>)> {
    let text = request
        .trim()
        .strip_prefix(JOIN_PREFIX)
        .context("not a Sharely join request")?;
    let bytes = crate::base64::from_base64url(text)?;
    proto::decode(&bytes).context("invalid join request")
}

/// The entry, signed by `me`, that adds the device in `request` to the account of
/// `chain`. Only approve a request whose fingerprint the user has compared with the
/// new device's screen.
pub fn approve(
    chain: &[ChainEntry],
    me: &DeviceKeys,
    request: &str,
    now: u64,
) -> Result<(ChainEntry, DeviceRecord)> {
    let (user_id, device, possession) = read_join_request(request)?;
    let set = verify_chain(chain).map_err(|error| anyhow::anyhow!("stored chain: {error}"))?;
    ensure!(set.user_id == user_id, "the request is for another account");
    ensure!(
        !set.is_active(&device.device_id),
        "that device is already in the account"
    );
    let op = ChainOp::Add {
        device: device.clone(),
        possession,
    };
    let entry = append(chain, me, op, now)
        .map_err(|error| anyhow::anyhow!("cannot add the device: {error}"))?;
    Ok((entry, device))
}

/// The entry, signed by `me`, that removes `device_id` from the account of `chain`.
/// A device cannot remove itself, and the last device cannot be removed.
pub fn revoke(
    chain: &[ChainEntry],
    me: &DeviceKeys,
    device_id: &DeviceId,
    now: u64,
) -> Result<ChainEntry> {
    ensure!(
        *device_id != me.public().device_id(),
        "revoke this device from another device of the account"
    );
    let set = verify_chain(chain).map_err(|error| anyhow::anyhow!("stored chain: {error}"))?;
    ensure!(
        set.is_active(device_id),
        "that device is not an active device of the account"
    );
    let op = ChainOp::Revoke {
        device_id: *device_id,
    };
    append(chain, me, op, now).map_err(|error| anyhow::anyhow!("cannot revoke the device: {error}"))
}

/// Fingerprint of a device in a join request, as `envelope::fingerprint` shows it.
pub fn device_fingerprint(device: &DeviceRecord) -> String {
    crate::fingerprint(&DevicePublicKeys {
        signing: device.signing_public,
        encryption: device.encryption_public,
    })
}
