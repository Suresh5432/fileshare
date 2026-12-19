//! Account device chains (ADR 0005).
//!
//! An account is the set of devices reachable from its genesis entry. Each later
//! entry names the hash of the one before it and is signed by a device that is
//! active at that point, so a server that stores the chain can withhold the tail
//! but cannot forge, reorder or edit entries. `verify_extension` additionally stops
//! it from rolling a client back to an older chain (for example, to undo a revoke).

use std::collections::BTreeMap;

use proto::{ChainEntry, ChainOp, DeviceId, DeviceRecord, UserId};

use crate::keys::{DeviceKeys, DevicePublicKeys, SIGNATURE_LEN, SignContext, verify};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChainError {
    Empty,
    Encoding,
    BadSequence { seq: u64 },
    BadPrevHash { seq: u64 },
    GenesisNotFirst { seq: u64 },
    GenesisNotSelfSigned,
    UnknownSigner { seq: u64 },
    BadSignature { seq: u64 },
    DeviceIdMismatch { seq: u64 },
    DuplicateDevice { seq: u64 },
    BadPossessionProof { seq: u64 },
    NotActive { seq: u64 },
    LastDevice { seq: u64 },
    Rollback,
    WrongAccount,
}

impl std::fmt::Display for ChainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "device chain rejected: {self:?}")
    }
}

impl std::error::Error for ChainError {}

/// The verified state of an account after replaying its chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceSet {
    pub user_id: UserId,
    /// Devices currently allowed to act for the account.
    pub active: BTreeMap<DeviceId, DeviceRecord>,
    /// Devices that were enrolled and later revoked. They can never return.
    pub revoked: BTreeMap<DeviceId, DeviceRecord>,
    pub head_hash: [u8; 32],
    pub len: u64,
}

impl DeviceSet {
    pub fn is_active(&self, device_id: &DeviceId) -> bool {
        self.active.contains_key(device_id)
    }

    pub fn public_keys(&self, device_id: &DeviceId) -> Option<DevicePublicKeys> {
        self.active.get(device_id).map(|device| DevicePublicKeys {
            signing: device.signing_public,
            encryption: device.encryption_public,
        })
    }
}

pub fn entry_hash(entry: &ChainEntry) -> Result<[u8; 32], ChainError> {
    let bytes = proto::encode(entry).map_err(|_| ChainError::Encoding)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sharely/v1/chain-entry");
    hasher.update(&bytes);
    Ok(hasher.finalize().into())
}

/// The bytes a chain entry's signature covers: every field except the signature.
fn signed_bytes(entry: &ChainEntry) -> Result<Vec<u8>, ChainError> {
    proto::encode(&(
        entry.seq,
        &entry.prev_hash,
        &entry.op,
        &entry.signer,
        entry.created_at,
    ))
    .map_err(|_| ChainError::Encoding)
}

fn possession_bytes(user_id: &UserId, device: &DeviceRecord) -> Result<Vec<u8>, ChainError> {
    proto::encode(&(user_id, device)).map_err(|_| ChainError::Encoding)
}

/// A record for `keys`, with the device id derived from the keys themselves.
pub fn device_record(keys: &DeviceKeys, name: &str) -> DeviceRecord {
    let public = keys.public();
    DeviceRecord {
        device_id: public.device_id(),
        signing_public: public.signing,
        encryption_public: public.encryption,
        name: name.to_owned(),
    }
}

fn record_matches_keys(device: &DeviceRecord) -> bool {
    DevicePublicKeys {
        signing: device.signing_public,
        encryption: device.encryption_public,
    }
    .device_id()
        == device.device_id
}

fn sign_entry(keys: &DeviceKeys, mut entry: ChainEntry) -> Result<ChainEntry, ChainError> {
    entry.signature = keys
        .sign(SignContext::DeviceChain, &signed_bytes(&entry)?)
        .to_vec();
    Ok(entry)
}

/// Start a new account whose first device is `keys`. The account's user id is
/// `entry_hash` of the returned entry.
pub fn genesis(keys: &DeviceKeys, name: &str, now: u64) -> Result<ChainEntry, ChainError> {
    let device = device_record(keys, name);
    sign_entry(
        keys,
        ChainEntry {
            seq: 0,
            prev_hash: [0; 32],
            signer: device.device_id,
            op: ChainOp::Genesis { device },
            created_at: now,
            signature: Vec::new(),
        },
    )
}

/// The new device's proof that it holds the keys in `device`, for `user_id`.
/// It signs this before the existing device enrolls it.
pub fn possession_proof(
    new_device_keys: &DeviceKeys,
    user_id: &UserId,
    device: &DeviceRecord,
) -> Result<Vec<u8>, ChainError> {
    Ok(new_device_keys
        .sign(SignContext::Pairing, &possession_bytes(user_id, device)?)
        .to_vec())
}

/// Append `op`, signed by `signer`, which must be active on the verified chain.
pub fn append(
    chain: &[ChainEntry],
    signer: &DeviceKeys,
    op: ChainOp,
    now: u64,
) -> Result<ChainEntry, ChainError> {
    let state = verify_chain(chain)?;
    let signer_id = signer.public().device_id();
    let next = ChainEntry {
        seq: state.len,
        prev_hash: state.head_hash,
        op,
        signer: signer_id,
        created_at: now,
        signature: Vec::new(),
    };
    let entry = sign_entry(signer, next)?;
    // Apply the same rules a verifier would, so a bad op is refused here and not
    // only by the next device to read the chain.
    let mut extended = chain.to_vec();
    extended.push(entry.clone());
    verify_chain(&extended)?;
    Ok(entry)
}

/// Replay a whole chain from genesis and return who is active now.
pub fn verify_chain(chain: &[ChainEntry]) -> Result<DeviceSet, ChainError> {
    let genesis_entry = chain.first().ok_or(ChainError::Empty)?;
    let ChainOp::Genesis { device } = &genesis_entry.op else {
        return Err(ChainError::GenesisNotFirst { seq: 0 });
    };
    if genesis_entry.seq != 0 || genesis_entry.prev_hash != [0; 32] {
        return Err(ChainError::BadSequence { seq: 0 });
    }
    if genesis_entry.signer != device.device_id || !record_matches_keys(device) {
        return Err(ChainError::GenesisNotSelfSigned);
    }
    check_signature(genesis_entry, &device.signing_public)?;

    let user_id = entry_hash(genesis_entry)?;
    let mut set = DeviceSet {
        user_id,
        active: BTreeMap::from([(device.device_id, device.clone())]),
        revoked: BTreeMap::new(),
        head_hash: user_id,
        len: 1,
    };

    for entry in &chain[1..] {
        let seq = entry.seq;
        if seq != set.len {
            return Err(ChainError::BadSequence { seq });
        }
        if entry.prev_hash != set.head_hash {
            return Err(ChainError::BadPrevHash { seq });
        }
        let signer = set
            .active
            .get(&entry.signer)
            .ok_or(ChainError::UnknownSigner { seq })?;
        check_signature(entry, &signer.signing_public)?;

        match &entry.op {
            ChainOp::Genesis { .. } => return Err(ChainError::GenesisNotFirst { seq }),
            ChainOp::Add { device, possession } => {
                if !record_matches_keys(device) {
                    return Err(ChainError::DeviceIdMismatch { seq });
                }
                if set.active.contains_key(&device.device_id)
                    || set.revoked.contains_key(&device.device_id)
                {
                    return Err(ChainError::DuplicateDevice { seq });
                }
                let proof: [u8; SIGNATURE_LEN] = possession
                    .as_slice()
                    .try_into()
                    .map_err(|_| ChainError::BadPossessionProof { seq })?;
                verify(
                    &device.signing_public,
                    SignContext::Pairing,
                    &possession_bytes(&set.user_id, device)?,
                    &proof,
                )
                .map_err(|_| ChainError::BadPossessionProof { seq })?;
                set.active.insert(device.device_id, device.clone());
            }
            ChainOp::Revoke { device_id } => {
                let Some(device) = set.active.remove(device_id) else {
                    return Err(ChainError::NotActive { seq });
                };
                if set.active.is_empty() {
                    return Err(ChainError::LastDevice { seq });
                }
                set.revoked.insert(*device_id, device);
            }
        }
        set.head_hash = entry_hash(entry)?;
        set.len += 1;
    }
    Ok(set)
}

/// Accept `fetched` only if it is the cached chain plus zero or more new entries.
/// This is what a client runs on every refresh, so a server can never hand back an
/// older chain or a different history for an account the client already knows.
pub fn verify_extension(
    cached: &[ChainEntry],
    fetched: &[ChainEntry],
) -> Result<DeviceSet, ChainError> {
    let state = verify_chain(fetched)?;
    if let Some(first) = cached.first()
        && entry_hash(first)? != state.user_id
    {
        return Err(ChainError::WrongAccount);
    }
    if fetched.len() < cached.len() || fetched[..cached.len()] != *cached {
        return Err(ChainError::Rollback);
    }
    Ok(state)
}

fn check_signature(entry: &ChainEntry, signing_public: &[u8; 32]) -> Result<(), ChainError> {
    let signature: [u8; SIGNATURE_LEN] = entry
        .signature
        .as_slice()
        .try_into()
        .map_err(|_| ChainError::BadSignature { seq: entry.seq })?;
    verify(
        signing_public,
        SignContext::DeviceChain,
        &signed_bytes(entry)?,
        &signature,
    )
    .map_err(|_| ChainError::BadSignature { seq: entry.seq })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enroll(
        chain: &mut Vec<ChainEntry>,
        signer: &DeviceKeys,
        new_device: &DeviceKeys,
        name: &str,
    ) {
        let user_id = verify_chain(chain).unwrap().user_id;
        let device = device_record(new_device, name);
        let possession = possession_proof(new_device, &user_id, &device).unwrap();
        let entry = append(chain, signer, ChainOp::Add { device, possession }, 2).unwrap();
        chain.push(entry);
    }

    #[test]
    fn genesis_add_and_revoke() {
        let phone = DeviceKeys::generate();
        let laptop = DeviceKeys::generate();
        let mut chain = vec![genesis(&phone, "phone", 1).unwrap()];
        let user_id = verify_chain(&chain).unwrap().user_id;
        assert_eq!(user_id, entry_hash(&chain[0]).unwrap());

        enroll(&mut chain, &phone, &laptop, "laptop");
        let set = verify_chain(&chain).unwrap();
        assert_eq!(set.active.len(), 2);
        assert_eq!(set.user_id, user_id, "user id never changes");

        let phone_id = phone.public().device_id();
        let revoke = append(
            &chain,
            &laptop,
            ChainOp::Revoke {
                device_id: phone_id,
            },
            3,
        )
        .unwrap();
        chain.push(revoke);
        let set = verify_chain(&chain).unwrap();
        assert!(!set.is_active(&phone_id));
        assert!(set.revoked.contains_key(&phone_id));

        // A revoked device can no longer sign entries.
        let tablet = DeviceKeys::generate();
        let device = device_record(&tablet, "tablet");
        let possession = possession_proof(&tablet, &user_id, &device).unwrap();
        assert_eq!(
            append(&chain, &phone, ChainOp::Add { device, possession }, 4),
            Err(ChainError::UnknownSigner { seq: 3 })
        );
    }

    #[test]
    fn last_device_cannot_be_revoked() {
        let phone = DeviceKeys::generate();
        let chain = vec![genesis(&phone, "phone", 1).unwrap()];
        let revoke = ChainOp::Revoke {
            device_id: phone.public().device_id(),
        };
        assert_eq!(
            append(&chain, &phone, revoke, 2),
            Err(ChainError::LastDevice { seq: 1 })
        );
    }

    #[test]
    fn server_cannot_forge_or_edit_entries() {
        let phone = DeviceKeys::generate();
        let laptop = DeviceKeys::generate();
        let mut chain = vec![genesis(&phone, "phone", 1).unwrap()];
        enroll(&mut chain, &phone, &laptop, "laptop");

        // Renaming the enrolled device breaks the signature.
        let mut edited = chain.clone();
        if let ChainOp::Add { device, .. } = &mut edited[1].op {
            device.name = "evil".into();
        }
        assert_eq!(
            verify_chain(&edited),
            Err(ChainError::BadSignature { seq: 1 })
        );

        // An entry the server signs with its own key has an unknown signer.
        let server = DeviceKeys::generate();
        let attacker = DeviceKeys::generate();
        let user_id = verify_chain(&chain).unwrap().user_id;
        let device = device_record(&attacker, "attacker");
        let possession = possession_proof(&attacker, &user_id, &device).unwrap();
        let mut forged = ChainEntry {
            seq: 2,
            prev_hash: verify_chain(&chain).unwrap().head_hash,
            op: ChainOp::Add { device, possession },
            signer: server.public().device_id(),
            created_at: 5,
            signature: Vec::new(),
        };
        forged = sign_entry(&server, forged).unwrap();
        let mut tampered = chain.clone();
        tampered.push(forged.clone());
        assert_eq!(
            verify_chain(&tampered),
            Err(ChainError::UnknownSigner { seq: 2 })
        );

        // Claiming an active device signed it does not help without its key.
        forged.signer = phone.public().device_id();
        tampered.pop();
        tampered.push(forged);
        assert_eq!(
            verify_chain(&tampered),
            Err(ChainError::BadSignature { seq: 2 })
        );
    }

    #[test]
    fn enrolling_requires_the_new_devices_own_proof() {
        let phone = DeviceKeys::generate();
        let victim = DeviceKeys::generate();
        let chain = vec![genesis(&phone, "phone", 1).unwrap()];
        let user_id = verify_chain(&chain).unwrap().user_id;
        let device = device_record(&victim, "someone else's laptop");
        // Proof signed by the wrong key.
        let possession = possession_proof(&phone, &user_id, &device).unwrap();
        assert_eq!(
            append(&chain, &phone, ChainOp::Add { device, possession }, 2),
            Err(ChainError::BadPossessionProof { seq: 1 })
        );
    }

    #[test]
    fn proof_for_one_account_does_not_enroll_into_another() {
        let laptop = DeviceKeys::generate();
        let alice = DeviceKeys::generate();
        let bob = DeviceKeys::generate();
        let alice_chain = vec![genesis(&alice, "alice", 1).unwrap()];
        let bob_chain = vec![genesis(&bob, "bob", 1).unwrap()];
        let alice_id = verify_chain(&alice_chain).unwrap().user_id;

        let device = device_record(&laptop, "laptop");
        let possession = possession_proof(&laptop, &alice_id, &device).unwrap();
        assert_eq!(
            append(&bob_chain, &bob, ChainOp::Add { device, possession }, 2),
            Err(ChainError::BadPossessionProof { seq: 1 })
        );
    }

    #[test]
    fn rollback_and_fork_are_rejected() {
        let phone = DeviceKeys::generate();
        let laptop = DeviceKeys::generate();
        let mut chain = vec![genesis(&phone, "phone", 1).unwrap()];
        enroll(&mut chain, &phone, &laptop, "laptop");
        let revoke = append(
            &chain,
            &laptop,
            ChainOp::Revoke {
                device_id: phone.public().device_id(),
            },
            3,
        )
        .unwrap();
        let mut newer = chain.clone();
        newer.push(revoke);

        assert!(verify_extension(&chain, &newer).is_ok());
        // Handing back the pre-revoke chain is a rollback.
        assert_eq!(verify_extension(&newer, &chain), Err(ChainError::Rollback));
        // A different account's chain is refused.
        let other = vec![genesis(&DeviceKeys::generate(), "x", 1).unwrap()];
        assert_eq!(
            verify_extension(&chain, &other),
            Err(ChainError::WrongAccount)
        );
    }

    #[test]
    fn revoked_device_cannot_be_re_added() {
        let phone = DeviceKeys::generate();
        let laptop = DeviceKeys::generate();
        let mut chain = vec![genesis(&phone, "phone", 1).unwrap()];
        enroll(&mut chain, &phone, &laptop, "laptop");
        let laptop_id = laptop.public().device_id();
        chain.push(
            append(
                &chain,
                &phone,
                ChainOp::Revoke {
                    device_id: laptop_id,
                },
                3,
            )
            .unwrap(),
        );

        let user_id = verify_chain(&chain).unwrap().user_id;
        let device = device_record(&laptop, "laptop");
        let possession = possession_proof(&laptop, &user_id, &device).unwrap();
        assert_eq!(
            append(&chain, &phone, ChainOp::Add { device, possession }, 4),
            Err(ChainError::DuplicateDevice { seq: 3 })
        );
    }
}
