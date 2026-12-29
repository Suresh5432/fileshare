//! Desktop platform key stores, which seal the device's key seed for
//! `ShareEngine::load_or_create_sealed_identity` (ADR 0003). The phone apps have
//! their own, in Kotlin and Swift.
//!
//! Windows, macOS and Linux have one each, with the same `seal` and `unseal`.

#[cfg(windows)]
pub mod dpapi;

#[cfg(target_os = "macos")]
pub mod keychain;

#[cfg(target_os = "linux")]
pub mod keyring;

#[cfg(any(target_os = "macos", target_os = "linux", test))]
mod sealed;
