//! The Linux desktop's keyring (the Secret Service, which GNOME Keyring and KWallet
//! provide). As on macOS, a random key is kept there and the seed is sealed under it
//! (`sealed`), so a copied database does not open on another computer or for another user.
//!
//! The keyring is unlocked when the user signs in, or asks for its password. It does not
//! tell programs apart: others the same user runs can read the key, as with DPAPI.
//!
//! Without a keyring the app does not open. A key in a file beside the database would
//! protect nothing, and a user could not tell.

use std::collections::HashMap;

use anyhow::{Context, Result, anyhow, ensure};
use secret_service::blocking::{Collection, SecretService};
use secret_service::{EncryptionType, Error};
use zeroize::{Zeroize, Zeroizing};

use crate::sealed::{self, SealKey};

const SERVICE: &str = "dev.sharely.device-seed";
const LABEL: &str = "Sharely device key";
const CONTENT_TYPE: &str = "application/octet-stream";

/// Seal `plaintext` under this user's keyring key, made on first use.
pub fn seal(plaintext: &[u8]) -> Result<Vec<u8>> {
    let key = on_own_thread(|| key_or_new(SERVICE))?;
    sealed::seal(&key, plaintext)
}

/// Open what `seal` returned. Fails if the keyring no longer has the key.
pub fn unseal(sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let key = on_own_thread(|| find_key(SERVICE))?.context(
        "the keyring no longer has the key that protects this device's identity, so it \
         cannot be opened",
    )?;
    sealed::unseal(&key, sealed)
}

/// The library waits for D-Bus with a runtime of its own, which panics inside another.
fn on_own_thread<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|scope| scope.spawn(work).join())
        .map_err(|_| anyhow!("could not talk to the keyring"))?
}

fn connect() -> Result<SecretService<'static>> {
    SecretService::connect(EncryptionType::Dh).map_err(|error| match error {
        Error::Unavailable => anyhow!(
            "Sharely keeps this device's key in the desktop's keyring, and none is running. \
             Install gnome-keyring or KWallet, sign in again and open Sharely."
        ),
        error => anyhow!(error).context("could not open the keyring"),
    })
}

fn attributes(service: &str) -> HashMap<&str, &str> {
    HashMap::from([("service", service), ("account", "seal-key")])
}

fn find_key(service: &str) -> Result<Option<SealKey>> {
    let keyring = connect()?;
    let found = keyring
        .search_items(attributes(service))
        .context("could not search the keyring")?;
    let Some(item) = found.unlocked.first().or(found.locked.first()) else {
        return Ok(None);
    };
    // Asks the user for the keyring's password if it is locked.
    item.unlock().context("the keyring was not unlocked")?;
    let stored = Zeroizing::new(
        item.get_secret()
            .context("the keyring refused to give Sharely its key")?,
    );
    ensure!(
        stored.len() == 32,
        "the keyring's item is not Sharely's key"
    );
    let mut key = SealKey::default();
    key.copy_from_slice(&stored);
    Ok(Some(key))
}

fn key_or_new(service: &str) -> Result<SealKey> {
    if let Some(key) = find_key(service)? {
        return Ok(key);
    }
    let mut key = sealed::random_key();
    let keyring = connect()?;
    let collection = default_collection(&keyring)?;
    collection
        .unlock()
        .context("the keyring was not unlocked")?;
    let replace = false;
    collection
        .create_item(LABEL, attributes(service), &key[..], replace, CONTENT_TYPE)
        .context("the keyring refused to keep Sharely's key")?;
    // What is read back is what a later start will find.
    key.zeroize();
    find_key(service)?.context("the keyring's key could not be read back")
}

/// A new user may have none yet: the keyring then asks for the password of a new one.
fn default_collection<'a>(keyring: &'a SecretService<'a>) -> Result<Collection<'a>> {
    match keyring.get_default_collection() {
        Err(Error::NoResult) => keyring.create_collection("Default keyring", "default"),
        found => found,
    }
    .context("could not open the default keyring")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a running keyring, and adds to it: `scripts/test-linux-keyring.sh` brings a
    /// throwaway one.
    #[test]
    #[ignore = "needs a running keyring"]
    fn the_key_is_made_once_and_opens_only_what_it_sealed() {
        let service = "dev.sharely.test";
        assert!(on_own_thread(|| find_key(service)).unwrap().is_none());
        let key = on_own_thread(|| key_or_new(service)).unwrap();
        assert_eq!(*on_own_thread(|| key_or_new(service)).unwrap(), *key);
        assert_eq!(*on_own_thread(|| find_key(service)).unwrap().unwrap(), *key);

        assert!(unseal(&[1; 60]).is_err(), "no key yet");
        let sealed = seal(&[7; 64]).unwrap();
        assert_eq!(unseal(&sealed).unwrap()[..], [7; 64]);
        assert_ne!(sealed, seal(&[7; 64]).unwrap(), "a fresh nonce");
    }
}
