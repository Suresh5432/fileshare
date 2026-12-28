# Remaining build work

Updated: 2026-12-27

This document lists what still has to be built before Sharely can be released on the
Play Store, the web, macOS and Windows, with the iOS app as an optional extra target.
`LAUNCH_AUDIT.md` tracks external evidence (review sign-off, device records,
signing); this document tracks missing product and engineering work.

It describes `master` up to #68 (device and session caps, opt-in crash reporting on
Android, the iOS "start over" screen, and the WebAssembly envelope exports).

Every item marked done is covered by tests in the Rust workspace and builds in CI
(Linux, macOS, Windows, the Android debug build and the iOS simulator build).
**Neither app has been run on a physical device yet**, so everything that depends on
real hardware is unverified: the camera and QR scanning, Android Keystore and the
Keychain, LAN discovery on real Wi-Fi, and background behaviour.

## First release scope

The first release is free and has limited usage and connection allowances. Paid plans
are built (Stripe, Google Play and the App Store, section 1.4) but stay off until a
provider is configured on the server; with none configured the apps offer no purchase.
The client must display usage and explain when limits are reached.

Initial free-tier usage limits follow `docs/build-design.md`: 2 GB per mailbox share,
5 GB mailbox quota, 7-day share expiry, 10 recipients per share, and 3 active share
links with a 2 GB link size cap. Server-backed relay use is rate-limited. LAN transfers
that do not use the server remain free and unlimited and have no connection-count cap.
An account on the free plan can have 5 active devices, each with 5 live server
sessions; the server enforces both (section 1.5).

## Status by target

| Target | What exists | State |
|---|---|---|
| Android (Play Store) | Compose app with tabs for Nearby, Inbox, People, Links, Clipboard, Notes, Folders, History, Settings and Account; keys sealed by Android Keystore | Feature-complete prototype; store submission and device testing remain open |
| iOS (optional) | SwiftUI app with the same tabs; keys sealed by the Keychain | Never run on a device; no App Store work started |
| Web | Share-link download page at `/l/<link_id>` and a first account dashboard at `/l/dashboard` (`apps/web-link`, React built with Vite) | Download page built, tested in Chromium, Firefox and WebKitGTK; the dashboard starts or joins an account, adds and removes devices, keeps contacts, exchanges files with them and its other devices, manages links by name, opens links it is given, connects several people nearby to share files both ways, and shows and upgrades the plan |
| macOS | Desktop app (`apps/desktop`) with the phone apps' screens; key sealed by the Keychain | Built and started in CI, never used on a real Mac; unsigned |
| Windows | The same desktop app; key sealed by DPAPI | Built and started in CI, never used on a real PC; unsigned |
| Server | Accounts, sign-in, mailbox, links, clipboard, document sync, billing, rate limits, device and session caps, crash reports, account deletion | Running at `https://sharely.shop` on one small machine with its own PostgreSQL (section 1.6); object storage and push delivery need provider credentials |

## Where things stand

| Area | Done | Open |
|---|---|---|
| 1. Shared work | 51 | 3 |
| 2. Android | 29 | 4 |
| 3. iOS (optional) | 7 | 3 |
| 4. Web (option A / B) | 2 / 11 | 1 / 0 |
| 5. macOS and Windows | 10 | 5 |

In total 110 items are done and 16 are open.

### Left for the first release

Decided on 2026-12-28: the apps are first offered on the website itself, not in Google
Play. The store items below stay open for later.

The first release is Android, free, with the web download page (option A). That
leaves 8 open items: the open ones in sections 1 (3), 2 (4) and 4 option A (1). iOS
and the desktop apps come later. None of the 8 is
code.

- Needs accounts, hosting or hardware:
  - the apps run on physical phones, the device matrix (1.7, section 2), and a large
    download in Safari on an iPhone (section 4, option A);
  - Play Console account and signing, the store forms, and the internal, closed and
    production tracks (section 2).
- Can wait until after a free launch:
  - the payment provider sandbox runs (1.4), since paid plans stay off;
  - the self-hosted relay (1.2); internet transfers use n0's relays until then.

### Left to finish the whole project

All 16 open items, grouped by what each one needs. The first 8 are the first
release above; the other 8 are the later targets.

| Target | Open | Code | Hosting or infrastructure | Accounts, stores or signing | Physical devices |
|---|---|---|---|---|---|
| First release (Android, server, download page) | 8 | 0 | 1 | 4 | 3 |
| iOS | 3 | 0 | 0 | 2 | 1 |
| Full web app | 0 | 0 | 0 | 0 | 0 |
| macOS and Windows | 5 | 0 | 0 | 4 | 1 |
| Total | 16 | 0 | 1 | 10 | 5 |

First release (8):

- Code (0): done.
- Hosting (1): the self-hosted relay (can wait until after launch).
- Accounts and stores (4): Play Console account, upload key and Play App Signing;
  the store forms and listing; the internal, closed and production tracks; the
  payment provider sandbox runs (can wait until after launch).
- Devices (3): a large download in Safari on an iPhone; both apps run on physical phones, and the Android device matrix.

iOS (3):

- Accounts (2): Apple Developer account, signing, the App Store Connect listing and
  privacy labels; TestFlight, then App Store review.
- Devices (1): LAN discovery on a real iPhone, which needs Apple's multicast
  entitlement.

Full web app (0): built. It goes live with the server, like the download page.

macOS and Windows (5):

- Code (0): done.
- Devices (1): the local-network permission, tried on a Mac.
- Signing and distribution (4): Apple Developer ID signing and notarization; a DMG or
  Mac App Store build; a Windows code-signing certificate; an MSIX or installer.

## Website features the phone apps lack (2026-12-27)

A comparison of the website's code with the Android and iPhone apps, feature by feature.
These are not counted in the table above. Done so far:

- [x] **Names instead of "Unknown device".** Apps that meet nearby tell each other the
      account's username, a receiver open to anyone shows it on the sender's radar, and the
      server confirms whose device it was (`POST /v1/people/devices`, `people_met`). Tested in
      `crates/server/tests/people.rs`, `crates/ffi/tests/people_chat.rs` and the transport's
      discovery test. iPhone screens compiled by CI only.
- [x] **Recent people lead somewhere.** A tap opens a sheet: send files (to a friend over the
      internet, to others on the same Wi-Fi), open the chat, or add them as a friend. After
      receiving from someone who is no friend, the page offers "Add friend", as the website does.
- [x] **Several files at once.** In the Files list, holding a file selects it; more taps add
      to the choice, and Save or Delete then acts on all of them.
- [x] **Look, help and chat lists.** Light, dark or as the phone; links to the support and
      privacy pages; chats by All, Unread and Groups, with favourites at the top (kept on
      the phone, not shared with the website); the notification question comes with the
      first visit to Chats.
- [x] **Accept or decline strangers.** Someone nearby who is not known can offer a file, and
      the phone asks first, with the name and size, before any of it is sent
      (`receive_file_asking`). This replaces the switch "Only from people I know"; the choice
      "People I know" still refuses everyone else. **New phones are now visible to everyone on
      the same Wi-Fi while Receive is open**, as the website is. Tested in `crates/ffi`.
- [x] **Inbox names, Save all, Delete.** File names come from the signed header; Delete tells
      the server that this device does not want the file (`dismiss_mailbox_share`).
- [x] **A bell.** The last 100 messages, files and requests are listed on the device, with
      switches for which of them interrupt.
- [x] **Sign out on the phone that made the account**, without a password. Its key stays in
      the account, marked as unused, and signing in brings it back.
- [x] **Phones and browsers meet nearby.** The apps join the server's nearby rooms
      (`crates/ffi/src/rooms.rs`, `crates/crypto/src/meeting.rs`), so the radar on Send shows
      browsers and phones on other networks beside those found on the Wi-Fi itself, which
      stay the faster way. The apps speak no WebRTC: a file between a phone and a browser
      goes as an encrypted one-download link, with that link's size limits. Tested between
      clients in `crates/ffi/tests/rooms.rs` and with real Chrome, both ways, in
      `apps/web-link/test/nearby.test.mjs`. Not yet tried on a phone.
- [x] **Receive code and QR**, typed or scanned by a sender, also from another network.
- [x] **One connection where both sides send**, on a screen of its own, reached from Home;
      more people join by its ID or QR.
- [x] **Who can see you** (Everyone or People I know) holds for the rooms too, and the phone is
      there while on Send as well as Receive. "Send to all" sends to everyone nearby at once.

- [x] **Push for messages, requests and invitations.** The server queues a wake-up without
      content (`chat`) for the devices of whoever it is for; the app then looks and shows
      its own notice. Tested in `crates/server/tests/chat.rs`. It reaches Android phones since
      2026-12-28; iPhones only once the Apple push credentials are set up.
- [x] **Contacts.** Found friends are shown by the name in the address book, and others can be
      invited: the phone's mail or messages open with the text, and the user sends it.
- [x] **Chat files and links.** A waiting file can be declined; an opened link is saved in
      Downloads (Android) or the Files app (iPhone); links made on the device keep their name
      and address there, sealed with its key, to copy, share or show as a QR.
- [x] **Chat comforts.** Keep a sticker, reaction counts, text size, background, a sound while
      the app is open, a look at a file before it goes, and "Try again" for what did not go.
- [x] **Pause and resume** for direct, nearby and chat transfers
      (`TransferWatch::set_paused`, `NearbyRooms::set_paused`). Transfers have their own
      database connection now, so chats and lists no longer wait for one. What the phone
      uploads in the background has no pause, only cancel.
- [x] **The account's history from all devices** (size, direction and time: the server knows
      no names), and **a QR code read from a saved picture**.

The iPhone parts of these were compiled by CI only. On an Android phone (2026-12-28), with
a browser on the other side: nearby files both ways, the shared connection, pause, chats,
reactions, declining, text size and background, links and the account history. Not tried
on a phone: stickers, invitations, and a QR code from a picture.

## Audit findings to fix (2026-12-22)

A code audit of the 76 ticked items, plus a check of master's download page,
Android share intent and history limit, found the items below. Checkboxes are not
changed here; each fix should change the code or the tracker, and then the tick.

Problems in the code on master (most urgent first):

- [x] **The share-link download page was broken on master.** Commit `ff313e3` had put
      the dashboard markup in `index.html`, so every real link showed the generic
      error. `index.html` is the download page again, the dashboard has its own
      `dashboard.html` at `/l/dashboard`, and the server and browser tests load the
      real pages.
- [x] **Android crashed on sharing into the app on Android 8 to 12.** `MainActivity`
      reads the shared file with `IntentCompat`, which works from API 26.
- [x] **Android history showed 200 entries, not 500.** It now asks for all 500.
- [x] **Browser key storage on the dashboard was incomplete.** The stored seed is now
      read back and signs in after a reload, "Forget this device" removes it, and the
      server serves `app.js`. Dashboard uploads, which declared too small a size and
      were always refused, work too.
- [x] **Android Account screen called the FFI directly.** The plan's state and calls
      are in `AccountViewModel` and `AccountRepository`; `PlanSection` only draws them.

Tracker entries that do not match the code:

- [x] **Section 1.4, "Remove purchase, checkout and subscription-management methods".**
      Reworded: only the local grant was removed; the server-verified methods stay.
- [x] **Section 1.5, chunk uploads "at the 4 MiB chunk size".** Corrected to the
      server's 16 MiB cap.
- [x] **Section 1.5, kept files: "until the object-storage item".** Corrected: their
      chunks go to object storage when it is configured.
- [x] **Section 2, "Folders tab: open, resend and remove files".** Files now have an
      Open action, which hands that one file to another app read-only.
- [x] **Section 2, "Cancel, retry and resume controls for background mailbox uploads".**
      Each upload has a Retry button (`retry_background_send`).
- [x] **Section 2, "Original file names and types".** Links and Folders save with the
      file's type, and Folders with its name instead of its hash.

Gaps with no code test or enforcement:

- [x] Accepted signals are remembered in the client database for as long as they would
      pass as fresh, so a replay is dropped after a restart too; tested against a
      server queue that offers the same signal again.
- [x] The stale-event guard for subscription updates is tested with updates arriving
      out of order, directly and through a late App Store notification.
- [x] Background sends to own devices (`send_to_own_devices_in_background`) are tested
      with two other devices, and with none.
- [x] A CLI-made share link is opened in Chrome and Firefox against the real server in
      CI (`apps/web-link/test/e2e.test.mjs`).
- [x] The Android crash handler stores a crash only while reporting is on, as the
      privacy text says, and changing the switch deletes reports not yet sent.

## 1. Shared work (blocks every target)

### 1.1 Client-to-server networking

`crates/net` (`sharely-net`) is the client side of the server API: a blocking HTTP
client with challenge-response sign-in. It is wired through the UniFFI facade into
both apps and the CLI, and tested against the real server and PostgreSQL.

- [x] Add an HTTP client to the client side and a configurable server URL
      (`SharelyClient.connect_server`; `https` only, `http` for localhost).
- [x] Account creation and device sign-in (`/v1/accounts`, `/v1/auth/challenge`,
      `/v1/auth/token`), with token refresh (`create_account`, `refresh_account`,
      `sign_in`; `sharely account create|show --server`).
- [x] Mailbox upload and download (`/v1/mailbox/...`): `send_to_contact_via_mailbox`,
      `send_to_own_devices_via_mailbox`, `send_to_group_via_mailbox`,
      `mailbox_inbox`, `receive_from_mailbox`; `sharely mailbox send|inbox|receive`.
      Downloads resume; uploads restart.
- [x] Share-link creation and upload (`/v1/links`): `create_share_link`,
      `list_share_links`, `delete_share_link`, and `open_share_link` to download a
      link inside the app; `sharely link create|list|delete|open`. A CLI-made link
      was opened and decrypted by the web page in a browser.
- [x] Clipboard sync and document sync against the server (`/v1/clipboard`,
      `/v1/sync/...`): `send_clipboard`, `receive_clipboard` (long poll),
      `sync_documents`; `sharely clipboard ...` and `sharely docs ...`.
- [x] Adding a device to an account: `join_request`, `describe_join_request`
      (fingerprint to compare), `approve_device`, `join_account`.
- [x] Device revocation: `revoke_device`; unsent document edits are re-sealed for the
      devices left.
- [x] Entitlement fetch from `/billing/entitlement` (`fetch_entitlement`).
- [x] Account deletion from the clients (`delete_account`); the device forgets the
      account locally and keeps its contacts, files and notes.
- [x] `sharely-net` (ureq, rustls, ring) cross-compiles for Android (cargo-ndk in the
      Android workflow) and Apple targets (the XCFramework build in CI).
- [x] The Android and iOS apps call all of the above: account, pairing, device
      removal, mailbox, share links, clipboard, notes and folders screens.
- [x] Mailbox uploads through signed chunk URLs and a platform background-transfer
      service: `set_background_uploader`, `send_to_contact_in_background`,
      `send_to_own_devices_in_background`, `background_upload_finished`,
      `resume_background_sends`, `cancel_background_send`. Chunks are staged as
      files and the send is kept in the client database, so it survives the app
      being stopped, and an upload resumes from the chunks the server has. Tested
      against the real server and PostgreSQL.
- [x] Implement `BackgroundUploader` in the apps and call `resume_background_sends`
      at launch: WorkManager on Android, a background `URLSession` on iOS
      (`BackgroundUploads.swift`), which iOS keeps uploading while the app is
      suspended or closed and relaunches it to report.
- [x] Mailbox as one more source for the receiver-driven LAN transfer, instead of a
      separate path. A share keeps its id and content key on every route
      (`ShareEngine::file_share`, `send_prepared_via_mailbox`; FFI
      `send_share_via_mailbox`), LAN and mailbox receives write to the same
      `share-<id>` file, and the receiver keeps the chunks it holds from either
      route: only the same share (same content key and chunk layout) into the same,
      still existing file resumes (`begin_receive`). A LAN retry no longer skips
      chunks whose file was deleted.
- [x] Push registration from the clients (`/v1/push/registration`):
      `register_push_token` ("apns" or "fcm") and `unregister_push_token`. Removing a
      device or deleting the account drops its token on the server. The apps still
      have to obtain a token from FCM or APNs and pass it in (sections 2 and 3).

### 1.2 Internet transfers

Devices on different networks can transfer directly over Iroh, through n0's public
relays when they cannot reach each other, or through the server mailbox when the
other device is offline.

- [x] Iroh in the FFI: `send_file_over_internet` signals the device
      (`sharely.receive`), waits for its presence and connects to the endpoint with
      its key; `receive_file_over_internet` publishes this device's presence, accepts
      one share from an own device or contact and withdraws it. Only the addressed
      device is accepted at the far end. `set_internet_mode` picks n0's relays
      (default) or direct connections only. The Android, iOS and desktop apps offer
      these in the Inbox.
- [x] Bind the Iroh endpoint key to the Sharely device identity: the endpoint's key
      is the device's Ed25519 signing key (`DeviceKeys::transport_secret`), so its
      endpoint id is the signing public key, and a transfer refuses a peer whose
      connection key is not the key of the device it identifies as.
- [ ] Deploy and rate-limit a self-hosted relay; validate Iroh builds on all targets.
- [x] Presence and signaling from the clients (`/v1/presence`, `/v1/signals`):
      `publish_presence`, `withdraw_presence`, `device_presence`, `send_signal` and
      `receive_signals`, for own devices and contacts only. Signals are signed by the
      sender's device key and dropped if unknown, stale (over 15 minutes) or
      replayed (also across restarts); they are not encrypted. Internet transfers use them to ask a device
      to receive, and presence to find it.

### 1.3 Device keys and peer trust

- [x] Android Keystore and iOS Keychain adapters; both apps open the client with
      `SharelyClient.withKeystore`, and seeds stored unsealed by earlier versions are
      sealed on first start (ADR 0003).
- [x] Contact and verification screens (People tab): add a contact by account ID
      (`add_account_contact`, whose chain must hash to that ID) or by device key,
      mark it verified, refresh an account contact's devices, rename and remove.
- [x] QR codes for contacts: the People tab shows this account's ID (or the device
      key) as a QR code; scanning one adds the contact (`add_contact_from_qr`) or
      upgrades an existing one (`verify_contact_by_qr`), recorded as `qr`
      verification.
- [x] Device pairing screens: the account ID and the join request are shown and
      scanned as QR codes (Sharely's own scanner on Android, VisionKit
      on iOS), or copied as text; approval shows the fingerprint to compare.
- [x] Nearby transfers limited to known devices: send to "my other devices" or a
      contact, and receive only from own devices and contacts by default. Unchecked
      transfers stay as an explicit, warned choice.
- [x] Nearby discovery names own devices and contacts by a signed answer to a fresh
      challenge; strangers see only an address.
- [x] iOS "start over" screen when the Keychain key cannot be unlocked
      (`StartupProblemView`): it explains the problem and can erase this device's
      data and start as a new device, as Android does. Not yet run on a device.
- [x] Recipient groups hold contacts: a send reaches each contact's current devices,
      including ones added later, and removing a contact removes it from its groups.
      Groups made earlier are converted when the database opens
      (`create_recipient_group` maps devices to their contacts; `create_contact_group`
      takes contacts).

### 1.4 Payments

Built and tested against mocked provider APIs; off until configured (`RUNBOOK.md`,
"Payments"). Launch free by leaving every provider unset.

- [x] Remove the local entitlement grant (`cache_entitlement`) from the FFI and the
      generated Kotlin and Swift bindings, so a client cannot give itself a plan. The
      server-verified purchase, checkout and portal methods below stay exported; a
      server with no provider configured offers nothing through them.
- [x] Purchase submission only through authenticated server verification
      (`submit_purchase`, `POST /billing/purchases`); the client caches only the
      entitlement the server returns.
- [x] Authenticated checkout and portal sessions (`checkout_url`,
      `billing_portal_url`; `sharely account upgrade|billing`): the account is bound
      through Checkout's `client_reference_id` and subscription metadata, a Stripe
      customer can belong to one account only, and redirects are configured `https`
      URLs, never taken from the request.
- [x] Google Play: purchases checked with the Play Developer API, bound to the
      account through the obfuscated account id, and acknowledged; Real-time Developer
      Notifications through authenticated Pub/Sub push (Google OIDC). The Android app
      buys through Play Billing (Account → Plan).
- [x] App Store: StoreKit 2 transactions and Server Notifications V2 verified as JWS
      chained to Apple Root CA - G3, bound to the account through `appAccountToken`;
      optional App Store Server API status checks.
- [x] Stripe as the hosted-checkout provider for web and desktop, with the Customer
      Portal for management.
- [x] Idempotent lifecycle processing (`payments/lifecycle.rs`): renewals, grace,
      account hold, pause, cancellation, expiry, upgrades, refunds and disputes
      (revoked, and cancelled at Stripe); stale events cannot roll a subscription back.
      Every event is stored before processing, and a worker retries failures and
      re-checks subscriptions with the provider every 10 minutes. Deleting an account
      cancels its Stripe subscriptions.
- [x] Integration tests against mocked Stripe, Google and Apple endpoints (real
      signatures, certificate chains and tokens; `crates/server/tests/payments.rs`),
      and webhook setup, failed-event handling and secret rotation in the runbook.
- [ ] Run each provider's sandbox end to end (Stripe test mode, a Play licence tester,
      a StoreKit sandbox account) once the accounts exist; the app purchase screens
      have not run on a device.

### 1.5 Server hardening

- [x] Verify free-tier usage enforcement and quota accounting for mailbox shares,
      expiry, recipients and active links against the documented limits above
      (`crates/server/tests/free_tier.rs`): expiry is capped at the plan's 7 days,
      expired or withdrawn shares and links stop counting, accounts don't share
      allowances, and a lapsed paid plan falls back to free. Accounts without a paid
      plan are now held to the `free` plan row, the one `/billing/entitlement`
      shows, instead of a copy of its limits in the code. Uploads can't exceed the
      size a share declared. A link whose downloads are used up still counts until
      it is deleted or expires.
- [x] Caps on active devices and live server sessions, set per plan
      (`account_limits`, migration 0017): free has 5 devices and 5 sessions per
      device, paid 20 and 10. The server refuses a device added beyond the cap, a
      revoked device frees its slot, and a new sign-in drops that device's oldest
      sessions (`crates/server/tests/account_limits.rs`). An operator can change a
      plan's caps in the table. LAN peer transfers are not connection-limited by the
      server.

- [x] Rate limiting per client address (strict for sign-in and account creation),
      with `429` and `Retry-After`; see `SHARELY_RATE_LIMITS` and
      `SHARELY_TRUST_PROXY` in `docs/operations/RUNBOOK.md`. Request bodies are
      capped at 2 MB, and chunk uploads at 16 MiB.
- [x] Account deletion: `POST /v1/accounts/{user_id}/delete`, confirmed by the
      device's signature over a fresh challenge, removes everything the server holds
      for the account. "Delete account" is in the Android and iOS Account tabs.
- [x] Account deletion from the web, which Google Play also requires for users who no
      longer have the app: `/account/delete` explains deletion in the app and takes a
      request (contact address and account details) that support verifies and carries
      out with `sharely-server delete-account` (runbook "Account deletion requests").
      Closed requests are deleted after 30 days.
- [x] Other devices of a deleted account, and a device another one removed, leave
      the account locally and say why: `account_status()` in the facade, shown in
      the Android and iOS Account tabs. A removal counts only if another device
      signed it, and a deletion only if the same server held the account before.
- [x] Chunk ciphertext in S3-compatible object storage (`SHARELY_S3_*`): mailbox,
      link and kept-file chunks are written to the bucket and their rows keep only
      the key; a trigger queues objects of deleted or rewritten rows for deletion.
      Postgres stays the default, and chunks stored there before stay readable. CI
      runs the server tests both ways (SeaweedFS for the bucket).
- [x] Push delivery from the server: FCM HTTP v1 with a service-account key and
      APNs over HTTP/2 with a token-signing key, every 5 seconds, with retries and
      removal of unregistered tokens (`SHARELY_FCM_SERVICE_ACCOUNT_FILE`,
      `SHARELY_APNS_*` in `docs/operations/RUNBOOK.md`). The Android and iOS
      apps register for and handle pushes: see their sections.
- [x] Rate limits shared between instances: `SHARELY_RATE_LIMITS=shared` keeps
      the buckets in Postgres (GCRA in `rate_limit_take`, migration 0013), with
      leased tokens so a request rarely costs a write, and per-process limits while
      the database is unreachable.
- [x] Synced-folder bodies are kept on the server (`/v1/files`) for as long as a
      folder lists them, encrypted with a key that only the folder document holds,
      so devices added later fetch them directly. Removing a file or deleting the
      folder deletes its body; `prune_kept_files` cleans up what a device missed.
      The plan's `kept_files_quota_bytes` (1 GiB free, 100 GiB paid) caps them; when
      full, a new body goes through the mailbox as before. Like the mailbox, the
      ciphertext is in object storage when `SHARELY_S3_*` is set, else in Postgres.
- [x] TLS termination and production secrets (`SHARELY_URL_SIGNING_KEY`):
      `deploy/` runs the server behind Caddy (certificates, HTTPS redirect, HSTS,
      a clean `X-Forwarded-For`); `SHARELY_ENV=production` refuses to start without
      the URL signing key and a metrics token, or with App Store sandbox purchases, a
      Stripe test key or rate limits off; `/metrics` takes a bearer token;
      `generate-production-secrets.sh` and a smoke test that checks TLS and the token.

### 1.6 Production hosting

- [x] Domain, pointed at the host; Caddy then gets the TLS certificate (runbook,
      "Production configuration"). `sharely.shop` points at the host, Caddy holds a
      Let's Encrypt certificate for it, and `scripts/check-production-smoke.sh
      https://sharely.shop` passed on 2026-12-25. Release builds of the apps start
      with that server when the repository variable `SHARELY_DEFAULT_SERVER` is set
      (Android and desktop release workflows; the `SHARELY_DEFAULT_SERVER` build
      setting on iOS); a development build still starts with none.
- [x] Deployed server, managed Postgres and object storage. The server runs on one
      1 GB machine with PostgreSQL beside it (`deploy/compose.single-host.yml`), not
      a managed database, and keeps chunk ciphertext in the bucket `sharely-chunks`
      in the same Oracle account (10 GB free). Checked on 2026-12-25: a 3 MB link
      made with the CLI was downloaded again unchanged, its 3 objects were in the
      bucket, and deleting the link removed them. Before real load it needs a larger
      machine or a managed database.
- [x] Backups, monitoring and alerts wired to `docs/operations/`; publish the backup
      retention period, since backups keep deleted accounts until they expire. The
      host writes a daily dump and keeps 7 days of them, on the same disk as the
      database, and copies each one to the bucket `sharely-backups`
      (`scripts/backup-to-bucket.sh`; the first copy and its checksum were seen there
      on 2026-12-25). An outside monitor (UptimeRobot, free plan) requests
      `/readyz` and the public pages every 5 minutes and emails the owner on a
      failure. `.github/workflows/uptime.yml` makes the same checks when GitHub's
      scheduler runs it, which it had not once done by the end of 2026-12-25. The privacy policy states the
      7-day retention. A dump fetched back from the bucket on 2026-12-25 matched its
      checksum and restored into a scratch database with all 30 tables and 18
      migrations. With the repository secret `SHARELY_METRICS_TOKEN` the uptime
      workflow also alerts on readiness failures and on 5xx responses above 1%
      (`scripts/check-server-metrics.py`). Not done: the database, webhook and
      billing alerts in `ALERTS.md` have no metrics behind them yet.
- [x] Published privacy-policy, support and account-deletion URLs:
      `https://sharely.shop/privacy`, `/support` and `/account/delete`, served by the
      server when `SHARELY_SUPPORT_EMAIL` is set. They name `support@sharely.shop`,
      which a forwarding service (ImprovMX, free plan) passes on to the owner's
      inbox; it only receives, so replies come from the owner's own address. The
      same setting publishes a home page at `/`, which says what Sharely is and
      leads to the web account, where a new link is offered as a QR code, to copy
      and to the share sheet. All web pages share one glass design, light and dark,
      and the web account shows a transfer's progress, with pause and cancel.
- [x] One look for both phone apps: four tabs (Home, Chats, People, Me), choosing
      several files at once from a photo grid or the system's picker, a radar and a
      list of friends to send to, and one screen that shows each file on its way with
      its speed. Sends report progress and can be cancelled per file
      (`send_file_watched`); a nearby receiver takes file after file.

### 1.7 External gates

Tracked in `LAUNCH_AUDIT.md`: external cryptographic review, real-device evidence,
provider sandbox evidence and release-signing evidence.

- [ ] Run both apps on physical phones and record the results
      (`DEVICE_MATRIX.md`). Nothing has been tried on a real device.

### 1.8 The website's features in the apps

- [x] Signing in with a password, a profile, friends, shared groups and chat on Android,
      iOS, macOS and Windows, with the same accounts as the website. All of it is in the
      shared core (`crates/ffi/src/{login,people,chat,profile,notices,pictures}.rs`), and
      each app has screens for it: friend requests, friends found among the phone's contacts
      (phones only), public and private groups, chat with stickers, reactions, editing and
      files that save themselves, a radar on Nearby, and notices of what is new. Tested in
      `crates/ffi/tests/people_chat.rs`, and on the desktop with two running apps
      (`apps/desktop/test/chats.test.mjs`). The Android and iOS screens have not been used
      on a device. Not in the apps: the connection page and receive codes, which need
      WebRTC (the apps send nearby and over the internet their own way), a bell with
      earlier notices, and chatting without internet. While an app is closed, a message is
      noticed only when the system lets the app look, on Android about every 15 minutes.

## 2. Android (Play Store)

### Project setup

The launcher resources, Gradle wrapper, signed AAB workflow and native builds for
32-bit ARM, 64-bit ARM and x86_64 are in place in this checkout. `versionCode` now
uses `SHARELY_ANDROID_VERSION_CODE` (required for release builds); `versionName` can
be set with `SHARELY_ANDROID_VERSION_NAME`. The production application ID and
release version values still need to be chosen.

- [x] `res/` directory: launcher icon, adaptive icon, app theme, strings.
- [x] Gradle wrapper (`gradlew`) checked in: Gradle's own 8.9 wrapper (jar checksum
      matches gradle.org), with the distribution checksum pinned; CI uses it.
- [x] `bundleRelease` (AAB) in the signed-release workflow, with bundle signature
      validation and checksummed APK/AAB artifacts.
- [x] Native libraries built for `armeabi-v7a`, `arm64-v8a` and `x86_64`, with
      CI checking that each output exists.
- [x] Move Android screen operations behind view models and repositories. Settings,
      Notes, History, Links, Clipboard, Folders, People, Inbox, Nearby and Account now
      use this pattern; Android UI screens no longer call the FFI client directly.
- [x] Add R8 keep rules for generated UniFFI bindings and JNA. Verify the minified
      release APK on a device before closing the release checklist item.

### Features

- [x] Android Keystore adapter, with a "start over" screen if its key is lost.
- [x] Save received and downloaded files where the user chooses ("Save as").
- [x] Screens for share links, clipboard sync, notes, the mailbox inbox and the device
      list.
- [x] Screens for contacts and recipient groups; the Inbox sends to a group.
- [x] Synced-folder screens (Folders tab): create and delete folders, add, open,
      resend and remove files.
- [x] QR pairing and QR contacts, with a scanner in the app's own design that reads
      the code on the phone.
- [x] Nearby tab limited to own devices and contacts by default, with named devices
      in discovery.
- [x] Delete account.
- [x] Foreground service for nearby and mailbox receives. Its notification shows
      each receive's progress (`TransferWatch`, reported per chunk) and has a
      Cancel action; the Nearby and Inbox screens show the same progress with a
      Cancel button.
- [x] Cancel, retry and resume controls for background mailbox uploads, including
      concurrent sends. Nearby and mailbox receives can be cancelled, waiting for a
      sender or mid-share; the chunks already received are kept, so receiving the
      same share again continues from there.
- [x] Original file names and types instead of `share-<id>`: the name travels sealed
      to the recipients (ADR 0010), received files are saved under it, and "Save"
      offers it with its type. Needs crypto review of the sealed manifest.
- [x] Share-sheet target (`ACTION_SEND`) accepts a file from another app and opens
      the "Send to" screen with that file selected; several files work too.
- [x] Transfer history: a History tab lists what this device sent and received
      (route, other end, size, when, and why a transfer failed), newest first, kept
      only on the device (last 500); received files can be saved again from it.
      Background uploads are listed once they finish or the server refuses them.
- [x] Settings screen for receive trust defaults, notification access and server
      configuration; first-launch onboarding explains the main transfer paths and
      free-tier limits.
- [x] Optional WorkManager background sync for notes and folders, with network
      constraints and a Settings toggle. It polls at the platform's minimum 15-minute
      interval, and at once when a push says there is something new. Clipboard receive
      still requires the app to be open because Android restricts background clipboard
      access.
- [x] Push wake-ups (`Push.kt`): a Firebase message that carries no content makes the
      app sync, or fetch who sent a file and show a notification. Settings → Wake-ups
      turns it off. It needs a Firebase project: its key on the server and the
      `SHARELY_FCM_*` settings in the build (RUNBOOK); without them the app builds and
      works as before. On at `https://sharely.shop` and tried on a phone (vivo I2012, Android
      14) on 2026-12-28: a file sent from the website was announced within two seconds. A
      file from a device added to the account meanwhile stayed silent; the core now looks
      the account up again when a file waits from a device it does not know.
- [x] Internet transfers in the Inbox tab: send straight to one device of the account
      or a contact, which gets a notification and accepts it there. Either side can
      cancel, also while waiting. Not yet tried on a device.
- [x] Optional Android directory sync for a user-selected SAF tree: WorkManager
      uploads new and changed files to a chosen synced folder. Android polls at its
      minimum 15-minute interval; removing a source file does not delete its synced
      copy. The app still keeps downloaded folder files inside its own storage.
- [x] Runtime notification permission requested before Android receives on API 33+.
- [x] Audited nearby-device permissions: LAN discovery uses socket-based UDP and
      `WifiManager.MulticastLock`; it does not use Wi-Fi Direct or another API that
      requires Android 13's `NEARBY_WIFI_DEVICES` runtime permission. Android 16's
      local-network protection is opt-in and temporarily uses `NEARBY_WIFI_DEVICES`;
      Android 17 requires `ACCESS_LOCAL_NETWORK` for apps targeting API 37 or higher.
      This app currently targets API 35. Physical-device discovery testing remains
      open; recheck permissions when raising target SDK or adopting Wi-Fi APIs that
      require them ([Android Wi-Fi permissions](https://developer.android.com/develop/connectivity/wifi/wifi-permissions),
      [local-network permission](https://developer.android.com/privacy-and-security/local-network-permission)).
- [x] Show free-tier usage limits and explain limit handling: Account → Show usage
      lists mailbox space, active links and synced-folder storage against the plan
      (`fetch_usage`, `GET /v1/usage`); refusals a plan limit causes come back as
      `LimitReached` with what frees room. Not yet built or tried on a device.
- [x] Crash reporting, off by default, with a switch in Settings. A crash is kept
      on the device (exception type and code frames only) and sent on a later launch
      to Sharely's own server (`POST /v1/crash-reports`, `submit_crash_report`), never
      to a third party. The server deletes reports after 30 days. Disclosed in
      `PRIVACY_DISCLOSURES.md` and `STORE_LISTING.md`. Not yet tried on a device; iOS
      has no crash reporting.

- [x] New versions (`Updates.kt`): the app is offered on the website, not in a store, so it
      asks the website for the newest version when it opens and shows a card on the Home
      tab. Tried on a phone with a stand-in list.

### Store submission

- [ ] Play Console account, upload key and Play App Signing.
- [ ] Privacy policy URL, account-deletion URL, Data Safety form (including Google
      Play services ML Kit for QR scanning), content rating, screenshots and feature
      graphic (`STORE_LISTING.md`). Written: the listing text, draft Data Safety and
      content-rating answers, the icon and the feature graphic. Left: the two URLs,
      screenshots from a phone, and entering it all in the Play Console.
- [ ] Device matrix run on physical phones (`DEVICE_MATRIX.md`).
- [ ] Internal track, then closed testing, then production.

## 3. iOS (optional App Store target)

The SwiftUI app mirrors the Android tabs and builds for the simulator in CI.

- [x] Background receives (`BackgroundWork.swift`). While the app is closed it announces
      files in the mailbox, or receives them if turned on in Settings: after a push, and
      when iOS grants background time. A receive cut short goes on in the next run. A
      transfer running when the user leaves the app gets about half a minute more; iOS
      allows no waiting for nearby senders in the background. (Mailbox sends upload in
      the background, through a background `URLSession`.) Not tried on a device.
- [x] Internet transfers in the Inbox tab, as on Android: send straight to one device of
      the account or a contact, which accepts it there. A push or, while the app is open,
      a look every ten seconds brings the request. iOS suspends the app soon after the
      user leaves it, so both sides keep it open. Not tried on a device.
- [x] Share extension (`apps/apple/ShareExtension`), so other apps can send to Sharely:
      up to 10 files, photos or videos at a time. It hands them to the app, which offers
      them on Inbox, Nearby and Links; iOS does not let it open the app itself. It needs
      the app group `group.dev.sharely.ios` in the signing profile. Built for the
      simulator only.
- [x] Retry, settings, onboarding and crash reporting, as on Android, besides original
      file names, transfer history, and receive progress with Cancel. Each background
      upload has a Retry button. Crash reporting is off by default and uses iOS's own
      records (MetricKit, `CrashReports.swift`), which hold code positions but no
      function names: keep each release's symbols file. Built for the simulator only.
- [x] APNs push (`Push.swift`): registers with Apple and the server, and wakes the app
      for files, notes and folders. Clipboard items are applied only while the app is
      open, as iOS allows. Not tried: it needs an Apple Developer account, a push key on
      the server and a real device.
- [x] The "start over" screen (section 1.3).
- [x] StoreKit purchases (Account → Plan), sent to the server for verification;
      transactions arriving later are delivered from app start. Not yet run on a
      device or against the sandbox.
- [ ] LAN discovery on a real iPhone. The local-network prompt text is set, but UDP
      broadcast needs Apple's multicast networking entitlement
      (`com.apple.developer.networking.multicast`), which must be requested from
      Apple.
- [ ] Apple Developer account, signing, App Store Connect listing and privacy labels.
- [ ] TestFlight, then App Store review.

## 4. Web

Decide the scope first.

### Option A: download page only

- [x] Host `apps/web-link/dist` behind the production server. The deployed server
      serves the page and its assets at `https://sharely.shop/l/` (checked on
      2026-12-25; no link has been downloaded through it yet).
- [ ] Browser testing on Chrome, Firefox and Safari, including large files where
      `showSaveFilePicker` is missing. In CI, Chrome, Firefox and WebKitGTK (the
      engine Safari is built on) download links made by the CLI from the real server
      without `showSaveFilePicker` (`apps/web-link/test/e2e.test.mjs`) and save a file at
      the 2 GB link limit (`large.test.mjs`), and Chrome also covers the save dialog path
      and phone and desktop sizes (`browser.test.mjs`). The
      `safari` job saves the 2 GB file in Safari on macOS; it first passed on
      2026-12-23. Left: a large file on an iPhone, where WebKit holds the whole file in
      memory.
- [x] Error, expired-link and mobile layouts: an invalid link, a link that expired,
      was removed or used up, and an interrupted download each have their own state,
      and the page adapts below 480 px (`apps/web-link/test/link.test.mjs` and
      `browser.test.mjs`).

### Option B: full web app

Browsers cannot do UDP discovery or raw TCP, so a web app works through the server
mailbox and links only.

- [x] Compile the client core (keys, envelopes, account chain) to WebAssembly.
      Device ids, auth challenge signing, public keys, fingerprints, envelopes, file
      names, join requests and account-chain verification, and creating an account and
      approving or removing devices. The browser re-sends the account's documents to
      the devices left, and the apps' document sync now looks for device changes
      first, so later edits reach a device approved elsewhere
      (`apps/web-link/test/e2e.test.mjs`).
- [x] Key storage in the browser (IndexedDB with non-extractable wrapping keys); the
      stored key signs in again after a reload.
- [x] Sign-in, device pairing, upload, inbox, link management and plan screens.
      A browser starts an account, or joins one with a request scanned or pasted on
      another device, adds and removes devices, keeps contacts, receives from and sends
      to them and the account's other devices, and manages links
      (`apps/web-link/test/e2e.test.mjs`, in Chrome, Firefox and WebKit). The plan and its
      usage are shown.
- [x] Hosted checkout for payments: "Upgrade" and "Manage billing" open Stripe's own
      pages, shown only where the server has Stripe configured, and the page waits for
      the plan to change on return. Tested in Chrome with stand-in billing answers;
      Stripe's own pages wait for the sandbox run in 1.4.
- [x] Static hosting, CSP and CORS configuration on the server: it serves the page
      with a strict CSP. The page and the API share one origin, and chunks go through
      the server even when they are kept in S3, so no CORS is needed and no other
      site is allowed in.
- [x] Sign-in to the web account with an email address or username and a password,
      and sharing a file by link with no account. Emailed codes confirm the
      address and reset the password, a known browser signs in by itself, and signing
      out frees the device's place (`docs/adr/0013-password-sign-in.md`,
      `crates/server/tests/logins.rs`, `apps/web-link/test/e2e.test.mjs`). The apps have
      this sign-in too (section 1.8). Phone numbers are not taken: confirming one needs
      a paid SMS service. Before a release: set the mail settings on the live server.
- [x] Nearby sharing between browsers at `/l/nearby`: anyone on the same internet
      connection, the account's devices and mutual contacts, or whoever types the same
      room code. Files go directly over WebRTC, or by a one-time encrypted link when the
      two cannot connect (`docs/adr/0014-nearby-in-the-browser.md`,
      `crates/server/tests/nearby.rs`, `apps/web-link/test/nearby.test.mjs`). Browsers
      and the apps do not find each other yet, and it has not been tried on real phones.
- [x] Adding a person by username or email address, with a request they accept, and
      groups a file can be sent to at once. Friends can be looked for among one's contacts, by
      email address only until accounts can have a phone number. A group is private or public, for the admin's friends to find
      and join, and its admin can be the only one who sends. The inbox names each file and lets the
      person accept or decline it, or saves files from friends by itself if they choose. Two
      people who shared a file nearby can become friends with a press each (`docs/adr/0015-people-and-groups.md`,
      `crates/server/tests/people.rs`, `apps/web-link/test/people.test.mjs`).
- [x] A profile page: 40 pictures to choose from, the account's age, and totals, times
      and a history of what was sent and received, without file names
      (`docs/adr/0016-profile.md`, `crates/server/tests/profile.rs`,
      `apps/web-link/test/profile.test.mjs`).
- [x] Chat between friends and in groups, with files, end-to-end encrypted, in one list
      with the last message of each, ticks for sent and seen, who is online, emoji, reactions, editing,
      deleting, blocking someone, and Sharely's own
      stickers or ones made from a picture. Two friends
      with their chat open are connected directly, and go on without internet. A bell keeps
      what happened, each a card that opens what it is about, and the system's notifications show while the page is
      open. Send and Receive show who is near on a radar, with a choice of who can see
      you (everyone, contacts or friends), and each menu item has its own
      screen (`docs/adr/0017-chat.md`, `crates/server/tests/chat.rs`,
      `apps/web-link/test/people.test.mjs`). Not built: notifications once the page is
      closed (web push). The symbol (`apps/web-link/src/logo.svg`)
      is on the web only; the apps still have their earlier icons.
- [x] Downloads on the web home page for Android, Windows and Mac, with the visitor's own
      device first; iPhone and Linux are led to the web app. The page lists what
      `deploy/downloads/apps.json` names ("App downloads" in the runbook).

## 5. macOS and Windows

Both share one desktop app, `apps/desktop` (Tauri, since the core is Rust). It has not
been used on a real Mac or PC yet.

### Shared desktop work

- [x] Desktop app project using the Rust core directly: a Tauri shell, plain web
      screens, and the logic in `crates/desktop`, which is tested without a window.
      Crash reporting is off by default, with a switch in Settings
      (`crates/desktop/src/crash.rs`); it reports failures inside the app's own code,
      not ones where the system ends the program.
- [x] The same screens as the phone apps: nearby send and receive, inbox, people,
      links, clipboard, notes, folders and account, plus history and settings. Tested in
      Chrome against the real server. Internet transfers are in the Inbox: the other side
      is asked first, except by own devices when the app receives by itself. Tested
      between two apps on one computer, not through a relay.
- [x] Drag and drop, a tray or menu-bar icon, receiving in the background, and
      choosing a directory to keep in sync with a folder. Background receiving is off
      until turned on in Settings and takes files only from own devices and contacts.
      The logic and screens are tested; the tray icon, notifications and dropping onto
      the window have not been tried on a real Mac or PC. Settings can make the app
      start when the user signs in, without its window if it has background work; that
      is not tried on a real Mac or PC either.
- [x] Syncing a real folder on disk, which suits desktops better than phones.
      `SharelyClient::sync_directory` (`crates/ffi/src/directory.rs`, over
      `crates/core/src/directory.rs`) brings a directory and a synced folder in line
      both ways, keeps both files when edits clash, and deletes nothing when the
      directory is missing or was replaced (ADR 0012). It is for Rust callers, so it
      is not in the bindings. In the desktop app: Folders → a folder → On this
      computer.
- [x] Auto-update. A release build looks once a day, says when there is a newer version,
      and installs it from Settings after checking its signature and version.
      `desktop-release.yml` (started by hand) builds the signed packages and the
      manifest. It has not been run: it needs an update key and an address to serve the
      files from (`apps/desktop/README.md`).
- [x] CI jobs that build and package both platforms (`desktop.yml`): a `.dmg` and a
      Windows installer, unsigned, after checking that the app starts.

### macOS

- [x] Keychain keystore adapter (`crates/keystore`): keeps a random key in the login
      keychain and seals the device's key under it, for the desktop app. Its Keychain
      test runs on macOS in CI.
- [ ] Local-network permission. The code is done: the app states why it asks
      (`Info.plist`), and when no device is found the Nearby screen leads to the
      setting. No entitlement is needed outside the App Store's sandbox. Left: check on
      a Mac that macOS asks and discovery then works.
- [ ] Apple Developer account, Developer ID signing and notarization.
- [ ] DMG for direct download, or a sandboxed build for the Mac App Store.

### Windows

- [x] `sharely-ffi` builds and its tests pass on Windows in CI.
- [x] DPAPI keystore adapter (`crates/keystore`): seals the device's key for the
      Windows user. The CLI uses it on Windows, and the desktop app can take it as it
      is. Tested on Windows in CI, including sealing an existing database.
- [x] Firewall handling for LAN discovery and transfers. The Nearby screen says when
      Windows Firewall blocks the app or has no rule for it, and with an administrator's
      yes replaces the rules by one for devices on the same network
      (`crates/desktop/src/firewall.rs`). CI tests the rules on Windows; the
      administrator prompt itself has not been tried on a real PC. Uninstalling leaves
      the rule behind.
- [ ] Code-signing certificate.
- [ ] MSIX or installer, for the Microsoft Store or direct download.

## 6. Suggested order

1. Run the Android app on physical phones and fix what turns up (section 1.7).
   Nothing has run on a real device yet, so this is the largest unknown.
2. Get a domain and deploy the server with managed Postgres and object storage; set
   up backups and monitoring; publish the privacy, support and account-deletion pages;
   host the web download page (1.6, section 4 option A).
3. Try a large download in Safari on an iPhone.
4. Play Store: Console account and signing, Data Safety and the listing, the internal
   track, then closed testing and production.
5. After launch, as wanted:
   - a Firebase project, to turn on push wake-ups in the Android app;
   - a self-hosted relay (1.2);
   - payments: configure the providers and run their sandboxes (1.4);
   - iOS (section 3);
   - the shared desktop app for macOS and Windows (section 5);
   - the full web app (section 4 option B).

## Needs you, not code

These cannot be done from the repository:

- developer accounts: Google Play Console, Apple Developer (and the multicast
  entitlement request), and a Windows signing certificate;
- a larger host or managed database before real load;
- store forms, screenshots and the privacy policy text;
- testing on physical phones;
- the external cryptographic review in `LAUNCH_AUDIT.md`.
