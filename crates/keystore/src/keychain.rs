//! macOS Keychain. A random key is kept in the user's login keychain, and the seed is
//! sealed under it (`sealed`), so a copied database does not open on another Mac or for
//! another user.
//!
//! macOS lets the program that made the item read it, and asks the user before any
//! other program may. It recognises a program by its code signature, so an unsigned
//! build is a new program each time it is built. That is why the CLI does not use this.
//!
//! This is the login keychain, not the data-protection keychain the iOS app uses: that
//! one is open only to apps signed with an entitlement from a provisioning profile. The
//! login keychain is not synchronised by iCloud.

use anyhow::{Context, Result, ensure};
use security_framework::os::macos::keychain::SecKeychain;
use zeroize::{Zeroize, Zeroizing};

use crate::sealed::{self, SealKey};

const SERVICE: &str = "dev.sharely.device-seed";
const ACCOUNT: &str = "seal-key";
/// `errSecItemNotFound` and `errSecDuplicateItem`.
const NOT_FOUND: i32 = -25300;
const DUPLICATE: i32 = -25299;

/// Seal `plaintext` under this user's Keychain key, made on first use.
pub fn seal(plaintext: &[u8]) -> Result<Vec<u8>> {
    let keychain = login_keychain()?;
    sealed::seal(&key_or_new(&keychain)?, plaintext)
}

/// Open what `seal` returned. Fails if the Keychain no longer has the key.
pub fn unseal(sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let key = find_key(&login_keychain()?)?.context(
        "the Keychain no longer has the key that protects this device's identity, so it \
         cannot be opened",
    )?;
    sealed::unseal(&key, sealed)
}

fn login_keychain() -> Result<SecKeychain> {
    SecKeychain::default().context("could not open the Keychain")
}

fn find_key(keychain: &SecKeychain) -> Result<Option<SealKey>> {
    match keychain.find_generic_password(SERVICE, ACCOUNT) {
        Ok((stored, _)) => {
            ensure!(stored.len() == 32, "the Keychain item is not Sharely's key");
            let mut key = SealKey::default();
            key.copy_from_slice(&stored);
            Ok(Some(key))
        }
        Err(error) if error.code() == NOT_FOUND => Ok(None),
        Err(error) => Err(error).context("the Keychain refused to give Sharely its key"),
    }
}

fn key_or_new(keychain: &SecKeychain) -> Result<SealKey> {
    if let Some(key) = find_key(keychain)? {
        return Ok(key);
    }
    let mut key = sealed::random_key();
    // Adding never replaces: a key another copy of the app made first is used instead.
    match keychain.add_generic_password(SERVICE, ACCOUNT, &key[..]) {
        Ok(()) => Ok(key),
        Err(error) if error.code() == DUPLICATE => {
            key.zeroize();
            find_key(keychain)?.context("the Keychain key could not be read back")
        }
        Err(error) => Err(error).context("the Keychain refused to keep Sharely's key"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use security_framework::os::macos::keychain::CreateOptions;

    /// A keychain of its own, so tests leave the user's alone.
    #[test]
    fn the_key_is_made_once_and_never_replaced() {
        let path = std::env::temp_dir().join(format!("sharely-{}.keychain", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let keychain = CreateOptions::new().password("test").create(&path).unwrap();
        assert!(find_key(&keychain).unwrap().is_none());
        let key = key_or_new(&keychain).unwrap();
        assert_eq!(*key_or_new(&keychain).unwrap(), *key);
        let again = keychain.add_generic_password(SERVICE, ACCOUNT, &[0; 32]);
        assert_eq!(again.unwrap_err().code(), DUPLICATE);
        assert_eq!(*find_key(&keychain).unwrap().unwrap(), *key);

        let reopened = SecKeychain::open(&path).unwrap();
        assert_eq!(*find_key(&reopened).unwrap().unwrap(), *key);

        let (_, item) = keychain.find_generic_password(SERVICE, ACCOUNT).unwrap();
        item.delete();
        assert!(find_key(&keychain).unwrap().is_none(), "the key is gone");
        keychain
            .add_generic_password(SERVICE, ACCOUNT, b"short")
            .unwrap();
        assert!(find_key(&keychain).is_err(), "not our key");
        let _ = std::fs::remove_file(&path);
    }
}
