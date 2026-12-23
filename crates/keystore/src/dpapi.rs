//! Windows Data Protection API. Windows encrypts under a key it derives from the
//! user's sign-in, so what `seal` returns opens only for the same Windows user, and
//! normally only on the same PC. Another user, or someone with a copy of the disk
//! or database, cannot open it. Programs running as the same user can: DPAPI does
//! not tell programs apart.

use anyhow::{Context, Result};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use zeroize::{Zeroize, Zeroizing};

/// Mixed into the encryption, so data another program sealed is not taken for a
/// seed. It is not a secret.
const ENTROPY: &[u8] = b"sharely/v1/device-seed";

/// Seal `plaintext` for the current Windows user.
pub fn seal(plaintext: &[u8]) -> Result<Vec<u8>> {
    let input = blob(plaintext)?;
    let entropy = blob(ENTROPY)?;
    let mut output = Output::empty();
    // SAFETY: the inputs point at slices that outlive the call, which only reads
    // them. `output` is empty and receives a buffer that `Output` frees.
    let done = unsafe {
        CryptProtectData(
            &input,
            null(),
            &entropy,
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output.0,
        )
    };
    if done == 0 {
        return Err(std::io::Error::last_os_error()).context("Windows could not protect the key");
    }
    Ok(output.bytes().to_vec())
}

/// Open what `seal` returned. Fails for another Windows user, on another PC, or if
/// the data was changed.
pub fn unseal(sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let input = blob(sealed)?;
    let entropy = blob(ENTROPY)?;
    let mut output = Output::empty();
    // SAFETY: as in `seal`; no description is asked for.
    let done = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            &entropy,
            null(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output.0,
        )
    };
    if done == 0 {
        return Err(std::io::Error::last_os_error()).context(
            "Windows could not open this device's key: it opens only for the Windows user \
             who made it, on the same PC",
        );
    }
    Ok(Zeroizing::new(output.bytes().to_vec()))
}

/// The API takes a mutable pointer but does not write through it.
fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).context("too much data to protect")?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

/// A buffer Windows allocated, wiped and freed when dropped.
struct Output(CRYPT_INTEGER_BLOB);

impl Output {
    fn empty() -> Self {
        Self(CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        })
    }

    fn bytes(&self) -> &[u8] {
        if self.0.pbData.is_null() {
            return &[];
        }
        // SAFETY: Windows filled in a live buffer of `cbData` bytes.
        unsafe { std::slice::from_raw_parts(self.0.pbData, self.0.cbData as usize) }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if self.0.pbData.is_null() {
            return;
        }
        // SAFETY: the buffer is live, only this value refers to it, and Windows
        // documents `LocalFree` as the way to free it.
        unsafe {
            std::slice::from_raw_parts_mut(self.0.pbData, self.0.cbData as usize).zeroize();
            LocalFree(self.0.pbData.cast());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharely_core::ShareEngine;

    #[test]
    fn seals_and_opens_and_refuses_changed_data() {
        let seed = [7u8; 64];
        let sealed = seal(&seed).unwrap();
        assert!(!sealed.windows(16).any(|part| part == &seed[..16]));
        assert_eq!(unseal(&sealed).unwrap()[..], seed);
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(unseal(&changed).is_err());
        assert!(unseal(&sealed[..sealed.len() / 2]).is_err());
        assert!(unseal(&[]).is_err());
    }

    #[test]
    fn a_stored_seed_is_sealed_once_and_keeps_its_identity() {
        let path =
            std::env::temp_dir().join(format!("sharely-dpapi-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let plain = ShareEngine::open(&path)
            .unwrap()
            .load_or_create_identity(
                "pc",
                |seed| Ok(seed.to_vec()),
                |stored| Ok(Zeroizing::new(stored.to_vec())),
            )
            .unwrap();
        for _ in 0..2 {
            let engine = ShareEngine::open(&path).unwrap();
            let device = engine
                .load_or_create_sealed_identity("ignored", seal, unseal)
                .unwrap();
            assert_eq!(device.keys.public(), plain.keys.public());
            assert_eq!(device.name, "pc");
        }
        // The seed is no longer there to read.
        let without = ShareEngine::open(&path).unwrap().load_or_create_identity(
            "pc",
            |seed| Ok(seed.to_vec()),
            |stored| Ok(Zeroizing::new(stored.to_vec())),
        );
        assert!(without.is_err());
        let _ = std::fs::remove_file(&path);
    }
}
