# Remaining build work

Audit date: 2026-12-19

This document lists what still has to be built before Sharely can be released on the
Play Store, the web, macOS and Windows. `LAUNCH_AUDIT.md` tracks external evidence
(review sign-off, device records, signing); this document tracks missing product and
engineering work. It was written from a read of the code and docs; builds and tests
were not run as part of the audit.

## First release scope

The first release is free and has limited usage and connection allowances. Payments
and paid plans are deferred. Define the allowances and enforce them on the server
before launch; the client must display current usage and explain when a limit is
reached. No purchase or checkout flow is required for the first release.

Initial free-tier usage limits follow the free defaults in `docs/build-design.md`:
2 GB per mailbox share, 5 GB mailbox quota, 7-day share expiry, 10 recipients per
share, and 3 active share links with a 2 GB link size cap. Server-backed relay use is
rate-limited. LAN transfers that do not use the server remain free and unlimited;
they have no connection-count cap. If the product intends a cap on concurrent devices
or server sessions, choose a numeric limit before release and enforce it server-side.

## Status by target

| Target | What exists | State |
|---|---|---|
| Android (Play Store) | One-screen Compose app: pick file, discover peers, send and receive over LAN | Prototype |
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
- [x] Mailbox uploads through signed chunk URLs and a platform background-transfer
      service: `set_background_uploader`, `send_to_contact_in_background`,
      `send_to_own_devices_in_background`, `background_upload_finished`,
      `resume_background_sends`, `cancel_background_send`. Chunks are staged as
      files and the send is kept in the client database, so it survives the app
      being stopped. Tested against the real server and PostgreSQL.
- [ ] Implement `BackgroundUploader` in the apps (WorkManager on Android, a
      background `URLSession` on iOS and macOS) and call `resume_background_sends`
      at launch.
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
      Unsent document edits are re-sealed for the devices left, and clipboard and
      document posts refused for a revoked recipient refresh the chain and retry.
      Tested against the real server and PostgreSQL.
- [x] Entitlement fetch from `/billing/entitlement` instead of the local cache only
      (`fetch_entitlement`).
- [ ] Expose the remaining endpoints through the UniFFI facade. The Kotlin and Swift
      bindings are regenerated for the methods above.
- [ ] Confirm `sharely-net` (ureq, rustls, ring) cross-compiles for the Android and
      Apple targets; only the Linux build has been run.
- [ ] Call the account methods from the Android and iOS apps.

### 1.2 Internet transfers

- [ ] Wire the Iroh transport into the FFI; it is opt-in for the CLI only and the apps
      use plain TCP.
- [ ] Bind the Iroh endpoint key to the Sharely device identity.
- [ ] Deploy and rate-limit a self-hosted relay; validate Iroh builds on all targets.
- [ ] Presence and signaling from the clients (`/v1/presence`, `/v1/signals`).

### 1.3 Device keys and peer trust

- [ ] Keystore adapter per platform and a switch to `SharelyClient.withKeystore`; the
      apps currently store the device key seed unsealed (ADR 0003).
- [ ] Contact, verification and contact-only transfer screens; `send_file` and
      `receive_file` trust whichever device answers (ADR 0009).
- [ ] Device pairing screens in the apps (QR code for the join request; the facade
      calls exist).

### 1.4 Payments

Deferred after the first release. Launch free with limited usage and connections;
define and enforce those limits under section 1.5 before launch. Do not block the
first release on billing providers or checkout. Payment groundwork can proceed in
parallel, but paid plans stay unavailable in the launch app until provider verification
and entitlement lifecycle handling are production-ready.

- [x] Remove purchase, checkout and subscription-management methods from the FFI and
      generated Kotlin and Swift bindings for the free release. Reintroduce purchase
      submission only when it routes through authenticated server verification and
      caches only server-issued entitlements.
- [ ] Add configured, authenticated checkout and portal sessions with validated
      account identity and redirect destinations before enabling paid plans.
- [ ] Server-side Google Play purchase verification and Pub/Sub notification intake.
- [ ] Server-side App Store verification (signed JWS notifications), if iOS/macOS ship
      through the App Store.
- [ ] A real hosted-checkout provider for web and desktop.
- [ ] Add idempotent subscription lifecycle processing for renewals, cancellations,
      refunds and chargebacks, with reconciliation and provider evidence.
- [ ] Add provider sandbox integration tests and document secret rotation and webhook
      operations before enabling paid plans.

### 1.5 Server hardening

- [ ] Move mailbox and link ciphertext from Postgres `BYTEA` to S3-compatible object
      storage.
- [ ] Rate limiting and request-size limits on public endpoints.
- [ ] Verify free-tier usage enforcement and quota accounting for mailbox shares,
      expiry, recipients and active links against the documented limits above.
- [ ] Define and enforce any intended concurrent-device or server-session cap; do not
      present LAN peer transfers as connection-limited by the server.
- [ ] Push delivery (FCM, APNs); notifications are only queued in `push_notifications`.
- [ ] Account deletion endpoint and data-deletion flow (required by Google Play).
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

- [x] `res/` directory includes a basic launcher icon and adaptive launcher resources.
- [x] Gradle wrapper (`gradlew`) is checked in.
- [x] `bundleRelease` (AAB) in the signed-release workflow.
- [x] `armeabi-v7a` native build support is enabled with `arm64-v8a` and `x86_64`.
- [ ] Split `MainActivity.kt` into screens, view models and a repository layer.

### Features

- [ ] Android Keystore adapter (section 1.3).
- [ ] Foreground service for transfers, with notification and progress; today the
      receiver must stay open and there is no progress display.
- [ ] Cancel, retry and resume controls; more than one transfer at a time.
- [ ] Open, export and share received files; they are saved in app-private storage
      with no way out.
- [ ] Original file names and types instead of `share-<id>`.
- [ ] Share-sheet target (`ACTION_SEND`) so other apps can send to Sharely.
- [ ] Transfer history, settings and onboarding screens.
- [ ] Screens for features already in the core: contacts, recipient groups, share
      links, clipboard sync, notes and folders, device list.
- [ ] Runtime permissions as needed (notifications on API 33+, nearby devices).
- [ ] Show free-tier usage and connection limits and explain limit handling.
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
5. Add payments after launch if needed; the first release is free with enforced
   usage and connection limits.
