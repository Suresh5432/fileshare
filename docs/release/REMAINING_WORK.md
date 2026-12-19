# Remaining build work

Audit date: 2026-12-19

This document lists what still has to be built before Sharely can be released on the
Play Store, the web, macOS and Windows. `LAUNCH_AUDIT.md` tracks external evidence
(review sign-off, device records, signing); this document tracks missing product and
engineering work. It was written from a read of the code and docs; builds and tests
were not run as part of the audit.

## Status by target

| Target | What exists | State |
|---|---|---|
| Android (Play Store) | Compose app with tabs for nearby transfer, mailbox inbox, share links, clipboard, notes and account/devices | Prototype |
| Web | Share-link download page at `/l/<link_id>` (`apps/web-link`) | Download only; no web app |
| macOS | Nothing; `apps/apple/Sharely.xcodeproj` targets iPhone only | Not started |
| Windows | `apps/windows/README.md`; the Rust workspace builds on Windows in CI | Not started |

## 1. Shared work (blocks every target)

### 1.1 Client-to-server networking

`crates/net` (`sharely-net`) is the client side of the server API: a blocking HTTP
client with challenge-response sign-in. Accounts, sign-in, entitlements, the
mailbox, share links, clipboard and document sync, and device pairing are wired through to the UniFFI facade and the CLI and tested against the
real server and PostgreSQL. The rest of the server API has no client yet, and no app
screen calls any of it.

- [x] Add an HTTP client to the client side and a configurable server URL
      (`SharelyClient.connect_server`; `https` only, `http` for localhost).
- [x] Account creation and device sign-in (`/v1/accounts`, `/v1/auth/challenge`,
      `/v1/auth/token`), with token refresh (`create_account`, `refresh_account`,
      `sign_in`; `sharely account create|show --server`).
- [x] Mailbox upload and download (`/v1/mailbox/...`): `send_to_contact_via_mailbox`,
      `send_to_own_devices_via_mailbox`, `mailbox_inbox`, `receive_from_mailbox`;
      `sharely mailbox send|inbox|receive`. Downloads resume; uploads restart.
- [ ] Mailbox uploads through signed chunk URLs and a platform background-transfer
      service (`BackgroundUploader`), so a send survives the app being suspended.
- [ ] Mailbox as one more source for the receiver-driven LAN transfer, instead of a
      separate path.
- [x] Share-link creation and upload (`/v1/links`): `create_share_link`,
      `list_share_links`, `delete_share_link`, and `open_share_link` to download a
      link inside the app; `sharely link create|list|delete|open`. A CLI-made link
      was opened and decrypted by the web page in a browser.
- [x] Clipboard sync and document sync against the server (`/v1/clipboard`,
      `/v1/sync/...`): `send_clipboard`, `receive_clipboard` (long poll),
      `sync_documents`; `sharely clipboard ...` and `sharely docs ...`. An item from
      a device not yet in the cached chain refreshes the chain once; one from a
      revoked device is skipped so it cannot stall sync.
- [x] Adding a device to an account from the clients: `join_request`,
      `describe_join_request` (fingerprint to compare), `approve_device`,
      `join_account`; `sharely account join-request|approve|join`.
- [x] Device revocation from the clients: `revoke_device`; `sharely account revoke`.
      Unsent document edits are re-sealed as snapshots for the devices left, and a
      device that missed the revocation refreshes its chain when the server refuses
      its post.
- [x] Entitlement fetch from `/billing/entitlement` instead of the local cache only
      (`fetch_entitlement`).
- [ ] Expose the remaining endpoints through the UniFFI facade. The Kotlin and Swift
      bindings are regenerated for the methods above.
- [ ] Confirm `sharely-net` (ureq, rustls, ring) cross-compiles for the Android and
      Apple targets; only the Linux build has been run.
- [x] Call the server features from the Android and iOS apps: account, pairing,
      device removal, mailbox, share links, clipboard and notes screens.

### 1.2 Internet transfers

- [ ] Wire the Iroh transport into the FFI; it is opt-in for the CLI only and the apps
      use plain TCP.
- [ ] Bind the Iroh endpoint key to the Sharely device identity.
- [ ] Deploy and rate-limit a self-hosted relay; validate Iroh builds on all targets.
- [ ] Presence and signaling from the clients (`/v1/presence`, `/v1/signals`).

### 1.3 Device keys and peer trust

- [x] Android Keystore and iOS Keychain adapters; both apps open the client with
      `SharelyClient.withKeystore`, and seeds stored unsealed by earlier versions are
      sealed on first start (ADR 0003). macOS and Windows adapters come with the
      desktop apps.
- [ ] iOS has no "start over" screen when the Keychain key is gone; every action
      reports the error instead.
- [x] Contact and verification screens in the apps (People tab): add a contact by
      account ID (`add_account_contact`, whose chain must hash to that ID) or by
      device key, mark it verified, refresh an account contact's devices
      (`refresh_contact`), rename and remove.
- [x] Nearby transfers limited to known devices in the apps: send to "my other
      devices" (`send_file_to_own_device`) or a contact (`send_file_to_contact`),
      and receive only from own devices and contacts
      (`receive_file_from_known_devices`) by default. Unchecked transfers
      (`send_file`, `receive_file`) stay as an explicit, warned choice, followed
      by an offer to save the device as a contact.
- [x] Nearby discovery names own devices and contacts: each search sends a fresh
      challenge, receivers sign it with their device key, and the searcher checks
      the signature against the devices it knows. Strangers see only an address.
      Choosing a named device picks it as the recipient.
- [x] Device pairing screens in the apps: the join request is copied or shared as
      text, and approval shows the fingerprint to compare.
- [x] Show and scan the account ID and the join request as QR codes (`qr_code`
      in the core; Google Play services code scanner on Android, VisionKit on
      iOS). Pasting the text still works.
- [x] QR codes for contacts: the People tab shows this account's ID (or the
      device key) as a QR code; scanning one adds the contact
      (`add_contact_from_qr`) or upgrades an existing one
      (`verify_contact_by_qr`, which refuses another person's code), recorded
      as `qr` verification.

### 1.4 Payments

- [ ] Replace the client stubs in `crates/ffi/src/lib.rs`: `submit_purchase` grants the
      paid plan locally, and `checkout_url` / `manage_url` return `checkout.example`.
- [ ] Server-side Google Play purchase verification and Pub/Sub notification intake.
- [ ] Server-side App Store verification (signed JWS notifications), if iOS/macOS ship
      through the App Store.
- [ ] A real hosted-checkout provider for web and desktop.
- [ ] Alternatively, launch free-only and defer this whole section.

### 1.5 Server hardening

- [ ] Move mailbox and link ciphertext from Postgres `BYTEA` to S3-compatible object
      storage.
- [x] Rate limiting per client address (strict for sign-in and account creation),
      with `429` and `Retry-After`; see `SHARELY_RATE_LIMITS` and
      `SHARELY_TRUST_PROXY` in `docs/operations/RUNBOOK.md`. Request bodies are capped
      at 2 MB, and chunk uploads at the 4 MiB chunk size.
- [ ] Push delivery (FCM, APNs); notifications are only queued in `push_notifications`.
- [x] Account deletion: `POST /v1/accounts/{user_id}/delete`, confirmed by the device's
      signature over a fresh challenge, removes everything the server holds for the
      account. "Delete account" in the Android and iOS Account tabs.
- [ ] Account deletion from the web, which Google Play also requires for users who
      no longer have the app: a page at the published deletion URL that signs in
      with a device, or a support process that verifies the request.
- [ ] Other devices of a deleted account only see sign-in failures; tell them the
      account is gone and leave it locally.
- [ ] TLS termination, production secrets, and `SHARELY_PAYMENTS_SANDBOX` unset.

### 1.6 Production hosting

- [ ] Domain and TLS certificate.
- [ ] Deployed server, managed Postgres and object storage.
- [ ] Backups, monitoring and alerts wired to `docs/operations/`.
- [ ] Published privacy-policy and support URLs.

### 1.7 External gates

Tracked in `LAUNCH_AUDIT.md`: external cryptographic review, real-device evidence,
provider sandbox evidence and release-signing evidence.

## 2. Android (Play Store)

### Project setup

- [ ] `res/` directory: launcher icon, adaptive icon, app theme, strings.
- [ ] Gradle wrapper (`gradlew`) checked in.
- [ ] `bundleRelease` (AAB) in the signed-release workflow; it builds an APK only and
      Play requires an AAB.
- [ ] `armeabi-v7a` in `scripts/build-android-native.sh`, or a documented decision to
      support 64-bit devices only.
- [ ] Split `MainActivity.kt` into screens, view models and a repository layer.

### Features

- [x] Android Keystore adapter (section 1.3).
- [ ] Foreground service for transfers, with notification and progress; today the
      receiver must stay open and there is no progress display.
- [ ] Cancel, retry and resume controls; more than one transfer at a time.
- [x] Save received and downloaded files where the user chooses ("Save as").
- [ ] Original file names and types instead of `share-<id>`.
- [ ] Share-sheet target (`ACTION_SEND`) so other apps can send to Sharely.
- [ ] Transfer history, settings and onboarding screens.
- [x] Screens for share links, clipboard sync, notes, the mailbox inbox and the
      device list.
- [x] Screens for contacts and recipient groups; the Inbox sends to a group
      (`send_to_group_via_mailbox`).
- [ ] A group stores device IDs, so it misses devices a contact adds later; store
      contacts in groups instead, or update groups when a contact is refreshed.
- [x] Synced-folder screens (Folders tab): create and delete folders, add, open,
      resend and remove files. Bodies move through the mailbox
      (`add_folder_file`, `fetch_folder_file`, `resend_folder_file`) and are
      checked against the folder's content hash.
- [ ] Folder bodies rely on a mailbox share that each device downloads once and
      that expires; a device added later, or one that lost its copy, needs another
      device to resend. Keep bodies on the server for as long as the folder lists
      them, under a storage quota.
- [ ] Syncing a real directory on disk (watching it and sending changed files);
      the apps keep folder files inside the app.
- [ ] Clipboard and notes sync only while their tab is open; background sync needs
      push notifications (FCM) and a worker.
- [ ] Runtime permissions as needed (notifications on API 33+, nearby devices).
- [ ] Play Billing integration, unless launching free-only.
- [ ] Crash reporting, with the choice disclosed in the privacy materials.

### Store submission

- [ ] Play Console account, upload key and Play App Signing.
- [ ] Privacy policy URL, Data Safety form, content rating, screenshots and feature
      graphic (`STORE_LISTING.md`).
- [ ] Device matrix run on physical phones (`DEVICE_MATRIX.md`).
- [ ] Internal track, then closed testing, then production.

## 3. Web

Decide the scope first.

### Option A: download page only

- [ ] Host `apps/web-link/dist` behind the production server.
- [ ] Browser testing on Chrome, Firefox and Safari, including large files where
      `showSaveFilePicker` is missing.
- [ ] Error, expired-link and mobile layouts.

### Option B: full web app

Browsers cannot do UDP discovery or raw TCP, so a web app works through the server
mailbox and links only.

- [ ] Compile the client core (keys, envelopes, account chain) to WebAssembly; only
      chunk verification and decryption are exported today.
- [ ] Key storage in the browser (IndexedDB with non-extractable wrapping keys).
- [ ] Sign-in, device pairing, upload, inbox, link management and plan screens.
- [ ] Hosted checkout for payments.
- [ ] Static hosting, CSP and CORS configuration on the server.

## 4. macOS and Windows

Both need an application built from scratch. Recommended: one shared desktop app
(Tauri fits, since the core is Rust) instead of two native shells.

### Shared desktop work

- [ ] Desktop app project using the Rust core directly.
- [ ] The same screens as Android: send, receive, contacts, history, links, settings.
- [ ] Drag and drop, tray or menu-bar presence, and receiving in the background.
- [ ] Auto-update.
- [ ] CI jobs that build and package both platforms.

### macOS

- [ ] Keychain keystore adapter.
- [ ] Local-network permission and entitlements.
- [ ] Apple Developer account, Developer ID signing and notarization.
- [ ] DMG for direct download, or a sandboxed build for the Mac App Store.

### Windows

- [ ] DPAPI keystore adapter (`apps/windows/README.md` names Secret Service, which is
      the Linux mechanism).
- [ ] `sharely-ffi` built and tested on Windows; CI skips that step today.
- [ ] Firewall prompt handling for LAN discovery and transfers.
- [ ] Code-signing certificate.
- [ ] MSIX or installer, for the Microsoft Store or direct download.

## 5. Suggested order

1. Client-to-server networking with real authentication (section 1.1).
2. Android: keystore, screens, background transfers, AAB; ship to a Play internal track.
3. Deploy the server and the web download page.
4. Shared desktop app for macOS and Windows.
5. Payments, or launch free-only and add them later.
