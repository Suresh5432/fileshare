//! Device identity keys, domain-separated signatures and content-key wrapping.
//!
//! Each device holds an Ed25519 signing key and an X25519 encryption key. Both are
//! generated here from operating-system randomness and exported only as a sealed
//! 64-byte seed blob (`DeviceKeys::to_seed`), which the platform keystore seals
//! (ADR 0003). Content keys are wrapped to recipient devices with HPKE
//! (RFC 9180, base mode, DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20-Poly1305).

use ed25519_dalek::Signer;
use hpke::{
    Deserializable, Kem as KemTrait, OpModeR, OpModeS, Serializable, aead::ChaCha20Poly1305,
    kdf::HkdfSha256, kem::X25519HkdfSha256,
};
use rand_core::{OsRng, RngCore};
use zeroize::Zeroizing;

use crate::{KEY_LEN, KeyBytes};

type Kem = X25519HkdfSha256;

pub const PUBLIC_KEY_LEN: usize = 32;
pub const SIGNATURE_LEN: usize = 64;
pub const SEED_LEN: usize = 64;
/// HPKE encapsulated key (32) + sealed content key (32) + AEAD tag (16).
pub const WRAPPED_KEY_LEN: usize = 80;

/// Every signature is made over `SIGN_PREFIX || context || 0x00 || message`, so a
/// signature produced for one purpose (an envelope) can never be replayed as another
/// (a receipt or a device-chain entry).
const SIGN_PREFIX: &[u8] = b"sharely/v1/sig/";
const WRAP_INFO: &[u8] = b"sharely/v1/wrap-content-key";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    InvalidLength,
    InvalidKey,
    BadSignature,
    UnwrapFailed,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::InvalidLength => "invalid key material length",
            Self::InvalidKey => "invalid public key",
            Self::BadSignature => "signature verification failed",
            Self::UnwrapFailed => "content key could not be unwrapped",
        };
        f.write_str(text)
    }
}

impl std::error::Error for KeyError {}

/// What a signature is for. Adding a variant never changes existing encodings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignContext {
    ShareHeader,
    ChunkIndex,
    Receipt,
    DeviceChain,
    AuthChallenge,
    Pairing,
    /// A device confirming its account should be deleted from the server.
    AccountDeletion,
    /// A receiver answering a nearby-discovery probe (`transport`).
    LanPresence,
    /// A device-to-device signal relayed through the server's signal queue.
    Signal,
}

impl SignContext {
    fn label(self) -> &'static [u8] {
        match self {
            Self::ShareHeader => b"share-header",
            Self::ChunkIndex => b"chunk-index",
            Self::Receipt => b"receipt",
            Self::DeviceChain => b"device-chain",
            Self::AuthChallenge => b"auth-challenge",
            Self::Pairing => b"pairing",
            Self::AccountDeletion => b"account-deletion",
            Self::LanPresence => b"lan-presence",
            Self::Signal => b"signal",
        }
    }
}

fn signing_input(context: SignContext, message: &[u8]) -> Vec<u8> {
    let label = context.label();
    let mut input = Vec::with_capacity(SIGN_PREFIX.len() + label.len() + 1 + message.len());
    input.extend_from_slice(SIGN_PREFIX);
    input.extend_from_slice(label);
    input.push(0);
    input.extend_from_slice(message);
    input
}

/// The public half of a device, as published in its device-chain entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DevicePublicKeys {
    pub signing: [u8; PUBLIC_KEY_LEN],
    pub encryption: [u8; PUBLIC_KEY_LEN],
}

impl DevicePublicKeys {
    /// Stable device identifier: BLAKE3 over both public keys, truncated to 16 bytes.
    pub fn device_id(&self) -> [u8; 16] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"sharely/v1/device-id");
        hasher.update(&self.signing);
        hasher.update(&self.encryption);
        let digest = hasher.finalize();
        let mut id = [0u8; 16];
        id.copy_from_slice(&digest.as_bytes()[..16]);
        id
    }

    pub fn verify(
        &self,
        context: SignContext,
        message: &[u8],
        signature: &[u8; SIGNATURE_LEN],
    ) -> Result<(), KeyError> {
        verify(&self.signing, context, message, signature)
    }
}

/// A device's private keys. Zeroized on drop.
pub struct DeviceKeys {
    signing: ed25519_dalek::SigningKey,
    encryption_secret: Zeroizing<[u8; KEY_LEN]>,
}

impl DeviceKeys {
    pub fn generate() -> Self {
        let mut seed = Zeroizing::new([0u8; SEED_LEN]);
        OsRng.fill_bytes(&mut seed[..]);
        Self::from_seed(&seed[..]).expect("generated seed has the right length")
    }

    /// Rebuild keys from a 64-byte seed unsealed by the platform keystore.
    pub fn from_seed(seed: &[u8]) -> Result<Self, KeyError> {
        if seed.len() != SEED_LEN {
            return Err(KeyError::InvalidLength);
        }
        let mut signing_seed = Zeroizing::new([0u8; 32]);
        signing_seed.copy_from_slice(&seed[..32]);
        let mut encryption_secret = Zeroizing::new([0u8; KEY_LEN]);
        encryption_secret.copy_from_slice(&seed[32..]);
        // Reject seeds hpke cannot use rather than failing later on first unwrap.
        <Kem as KemTrait>::PrivateKey::from_bytes(&encryption_secret[..])
            .map_err(|_| KeyError::InvalidKey)?;
        Ok(Self {
            signing: ed25519_dalek::SigningKey::from_bytes(&signing_seed),
            encryption_secret,
        })
    }

    /// A key for what this device keeps for itself and should not lie open in its database.
    pub fn storage_key(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(blake3::derive_key(
            "sharely 2026 device storage v1",
            &self.to_seed()[..],
        ))
    }

    /// The 64-byte seed to hand to the keystore for sealing. Never store it unsealed.
    pub fn to_seed(&self) -> Zeroizing<[u8; SEED_LEN]> {
        let mut seed = Zeroizing::new([0u8; SEED_LEN]);
        seed[..32].copy_from_slice(&self.signing.to_bytes());
        seed[32..].copy_from_slice(&self.encryption_secret[..]);
        seed
    }

    /// The Ed25519 signing key's 32-byte secret, for the Iroh endpoint, so that the
    /// endpoint's id is this device's signing public key and a QUIC connection
    /// proves which device is on the other end. Never store or send it.
    ///
    /// Sharing the key is safe because the two protocols' signed messages cannot
    /// be mistaken for each other: every Sharely signature covers
    /// `SIGN_PREFIX || context || 0x00 || message`, while Iroh signs TLS 1.3
    /// handshakes (which start with 64 spaces), 16- or 32-byte values derived from
    /// relay challenges and TLS exporters, and pkarr records (which start with
    /// `3:seq`).
    pub fn transport_secret(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.signing.to_bytes())
    }

    pub fn public(&self) -> DevicePublicKeys {
        let secret = self.hpke_secret();
        let public = <Kem as KemTrait>::sk_to_pk(&secret);
        let mut encryption = [0u8; PUBLIC_KEY_LEN];
        encryption.copy_from_slice(&public.to_bytes());
        DevicePublicKeys {
            signing: self.signing.verifying_key().to_bytes(),
            encryption,
        }
    }

    pub fn sign(&self, context: SignContext, message: &[u8]) -> [u8; SIGNATURE_LEN] {
        self.signing
            .sign(&signing_input(context, message))
            .to_bytes()
    }

    /// Recover a content key wrapped to this device. `aad` must match what the
    /// sender bound, normally the share id.
    pub fn unwrap_content_key(
        &self,
        wrapped: &[u8],
        aad: &[u8],
    ) -> Result<Zeroizing<KeyBytes>, KeyError> {
        if wrapped.len() != WRAPPED_KEY_LEN {
            return Err(KeyError::InvalidLength);
        }
        let encapped = <Kem as KemTrait>::EncappedKey::from_bytes(&wrapped[..32])
            .map_err(|_| KeyError::UnwrapFailed)?;
        let plaintext = Zeroizing::new(
            hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, Kem>(
                &OpModeR::Base,
                &self.hpke_secret(),
                &encapped,
                WRAP_INFO,
                &wrapped[32..],
                aad,
            )
            .map_err(|_| KeyError::UnwrapFailed)?,
        );
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        if plaintext.len() != KEY_LEN {
            return Err(KeyError::UnwrapFailed);
        }
        key.copy_from_slice(&plaintext);
        Ok(key)
    }

    fn hpke_secret(&self) -> <Kem as KemTrait>::PrivateKey {
        <Kem as KemTrait>::PrivateKey::from_bytes(&self.encryption_secret[..])
            .expect("validated in from_seed")
    }
}

impl std::fmt::Debug for DeviceKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceKeys")
            .field("public", &self.public())
            .finish_non_exhaustive()
    }
}

const AUTH_AUDIENCE: &[u8] = b"sharely-server-auth/v1";

/// The message a device signs, under `SignContext::AuthChallenge`, to log in to the
/// server. Shared by the server and its clients so the two cannot drift.
pub fn auth_message(nonce: &[u8], device_id: &[u8; 16]) -> Vec<u8> {
    let mut message = Vec::with_capacity(AUTH_AUDIENCE.len() + nonce.len() + 16);
    message.extend_from_slice(AUTH_AUDIENCE);
    message.extend_from_slice(nonce);
    message.extend_from_slice(device_id);
    message
}

/// What a device signs to delete its account: the account and a fresh
/// one-time challenge from `POST /v1/auth/challenge`.
pub fn account_deletion_message(user_id: &[u8; 32], nonce: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(AUTH_AUDIENCE.len() + 32 + nonce.len());
    message.extend_from_slice(AUTH_AUDIENCE);
    message.extend_from_slice(user_id);
    message.extend_from_slice(nonce);
    message
}

pub fn verify(
    signing_public: &[u8; PUBLIC_KEY_LEN],
    context: SignContext,
    message: &[u8],
    signature: &[u8; SIGNATURE_LEN],
) -> Result<(), KeyError> {
    let key = ed25519_dalek::VerifyingKey::from_bytes(signing_public)
        .map_err(|_| KeyError::InvalidKey)?;
    let signature = ed25519_dalek::Signature::from_bytes(signature);
    // `verify_strict` rejects small-order keys and malleable signatures.
    key.verify_strict(&signing_input(context, message), &signature)
        .map_err(|_| KeyError::BadSignature)
}

/// Wrap a content key to one recipient device's X25519 public key.
pub fn wrap_content_key(
    recipient_encryption_public: &[u8; PUBLIC_KEY_LEN],
    content_key: &KeyBytes,
    aad: &[u8],
) -> Result<[u8; WRAPPED_KEY_LEN], KeyError> {
    let public = <Kem as KemTrait>::PublicKey::from_bytes(recipient_encryption_public)
        .map_err(|_| KeyError::InvalidKey)?;
    let (encapped, sealed) = hpke::single_shot_seal::<ChaCha20Poly1305, HkdfSha256, Kem>(
        &OpModeS::Base,
        &public,
        WRAP_INFO,
        content_key,
        aad,
    )
    .map_err(|_| KeyError::InvalidKey)?;
    let mut wrapped = [0u8; WRAPPED_KEY_LEN];
    wrapped[..32].copy_from_slice(&encapped.to_bytes());
    if sealed.len() != WRAPPED_KEY_LEN - 32 {
        return Err(KeyError::InvalidLength);
    }
    wrapped[32..].copy_from_slice(&sealed);
    Ok(wrapped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_round_trip_keeps_identity() {
        let keys = DeviceKeys::generate();
        let restored = DeviceKeys::from_seed(&keys.to_seed()[..]).unwrap();
        assert_eq!(keys.public(), restored.public());
        assert_eq!(keys.public().device_id(), restored.public().device_id());
    }

    #[test]
    fn signatures_are_bound_to_context() {
        let keys = DeviceKeys::generate();
        let public = keys.public();
        let signature = keys.sign(SignContext::Receipt, b"share-1 downloaded");

        assert!(
            public
                .verify(SignContext::Receipt, b"share-1 downloaded", &signature)
                .is_ok()
        );
        assert_eq!(
            public.verify(SignContext::ShareHeader, b"share-1 downloaded", &signature),
            Err(KeyError::BadSignature)
        );
        assert_eq!(
            public.verify(SignContext::Receipt, b"share-1 declined", &signature),
            Err(KeyError::BadSignature)
        );
    }

    #[test]
    fn wrapped_key_opens_only_for_its_device_and_aad() {
        let alice = DeviceKeys::generate();
        let mallory = DeviceKeys::generate();
        let content_key = crate::random_key();
        let wrapped =
            wrap_content_key(&alice.public().encryption, &content_key, b"share-a").unwrap();

        assert_eq!(wrapped.len(), WRAPPED_KEY_LEN);
        assert_eq!(
            *alice.unwrap_content_key(&wrapped, b"share-a").unwrap(),
            content_key
        );
        assert_eq!(
            mallory.unwrap_content_key(&wrapped, b"share-a"),
            Err(KeyError::UnwrapFailed)
        );
        assert_eq!(
            alice.unwrap_content_key(&wrapped, b"share-b"),
            Err(KeyError::UnwrapFailed)
        );
    }

    #[test]
    fn seed_of_wrong_length_is_rejected() {
        assert_eq!(
            DeviceKeys::from_seed(&[0u8; 63]).unwrap_err(),
            KeyError::InvalidLength
        );
    }
}
