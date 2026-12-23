//! Desktop platform key stores, which seal the device's key seed for
//! `ShareEngine::load_or_create_sealed_identity` (ADR 0003). The phone apps have
//! their own, in Kotlin and Swift.
//!
//! Windows and macOS have one each, with the same `seal` and `unseal`. Elsewhere only
//! the tests of `sealed` are built.

#[cfg(windows)]
pub mod dpapi;

#[cfg(target_os = "macos")]
pub mod keychain;

#[cfg(any(target_os = "macos", test))]
mod sealed;
