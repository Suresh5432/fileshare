# ADR-0003: Device keystore sealing

The platform keystore seals the core-generated Ed25519 and X25519 seeds. It exposes
`seal(bytes)` and `unseal(bytes)`; signing and network identity operations remain in the core.

## Implementation

- `SharelyClient::with_keystore` stores `"sharely-sealed-seed/1\0"` followed by what
  the keystore's `seal` returned. A stored seed without that prefix is the unsealed
  64-byte seed that `SharelyClient::new` keeps. The first open with a keystore seals
  it in place, after checking that `unseal` gives it back. The device keeps its ID.
  After that, `new` refuses the database.
- **Android** (`DeviceKeystore.kt`): an AES-256-GCM key in Android Keystore, backed
  by StrongBox where the phone has one and by the TEE otherwise. The key never
  leaves the keystore. It needs no user authentication, so transfers can run in the
  background. The app sets `allowBackup="false"`.
- **iOS** (`DeviceKeystore.swift`): a random 256-bit key stored as a Keychain item
  with `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`, never synchronised, used
  with CryptoKit AES-GCM. The database folder is excluded from backups. The Secure
  Enclave was not used, because it holds only P-256 keys and the simulator has none.
- **Windows** (`crates/keystore`, `dpapi.rs`): the Data Protection API in the user's
  scope, with no prompt. The sealed seed opens only for the same Windows user, normally
  only on the same PC. Other programs run by that user can open it too, since DPAPI
  does not tell programs apart. The CLI uses it on Windows; on Linux and macOS the CLI
  has no key store, and its database holds the seed unsealed.
- **macOS** (`crates/keystore`, `keychain.rs`): a random 256-bit key in the user's login
  keychain, used with ChaCha20-Poly1305. macOS asks the user before another program may
  read the item. It tells programs apart by code signature, so the CLI, which is built
  unsigned, does not use it. The data-protection keychain of the iOS app was not used,
  because it needs an entitlement only provisioned apps have.
- **Linux** (`crates/keystore`, `keyring.rs`): a random 256-bit key in the desktop's
  keyring, over the Secret Service that GNOME Keyring and KWallet provide, used with
  ChaCha20-Poly1305. The keyring opens at sign-in or asks for its password. Other programs
  the same user runs can read the key. Without a keyring the desktop app does not open and
  says why: a key in a file beside the database would protect nothing. The CLI does not
  use it, since servers have no keyring.
- If the key is gone, the device's keys cannot be recovered. This happens, for
  example, when a copied database is opened on another phone. Opening then fails.
  Android shows a screen that can erase the device and start it over as a new one;
  it then has to join its account again.
