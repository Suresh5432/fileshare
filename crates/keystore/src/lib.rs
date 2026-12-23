//! Desktop platform key stores, which seal the device's key seed for
//! `ShareEngine::load_or_create_sealed_identity` (ADR 0003). The phone apps have
//! their own, in Kotlin and Swift.
//!
//! Only Windows has one so far; elsewhere this crate is empty.

#[cfg(windows)]
pub mod dpapi;
