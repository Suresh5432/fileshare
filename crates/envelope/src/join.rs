//! A new device's request to join an account.

use anyhow::{Context, Result};
use crypto::chain::{device_record, possession_proof};
use crypto::keys::{DeviceKeys, DevicePublicKeys};
use proto::DeviceRecord;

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

/// Fingerprint of a device in a join request, as `envelope::fingerprint` shows it.
pub fn device_fingerprint(device: &DeviceRecord) -> String {
    crate::fingerprint(&DevicePublicKeys {
        signing: device.signing_public,
        encryption: device.encryption_public,
    })
}
