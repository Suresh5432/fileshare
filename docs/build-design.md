# Sharely: build design

Companion to *Cross-device sharing app: system design spec* (Dec 18, 2026). The spec says
what the system is. This document says how to build it: what to change in the spec before
coding, the decisions the spec leaves open, the protocols it does not define, and the order
of work starting from an empty repository on a Linux dev machine.

Section numbers like "spec §5" refer to the spec.

## 1. Summary

- The spec's architecture stands: one Rust core, thin native apps, blind server, modular
  monolith plus stateless relays. Nothing here changes that shape.
- Six things in the spec do not work as written or are undefined (section 2). Two of them
  affect `proto` types, so they must be settled before WP-02 is written.
- Build the simulator and a CLI client before any native app. Phase 1's exit criteria
  (1 GB over LAN, kill and resume) can be met and gated in CI on this machine with no phone.
- Transfers are receiver-driven: the receiver holds a bitmap of missing chunks and pulls
  them from whatever sources exist. Resume, route switching, multi-source download and the
  mailbox all fall out of that one mechanism.
- Paid plans are a seventh server module, `billing`, fed by the App Store, Google Play and
  a hosted card checkout. Only server-costing features are gated; local transfers stay
  free (section 9).
- Recommended scope cut: ship saved groups in phase 3 as named recipient lists using
  per-device key wrapping, and move MLS to after the private beta.

## 2. Spec corrections to settle first

Each of these needs a short ADR in `docs/adr/` and an edit to the spec section named.

### 2.1 The chunk nonce does not fit (spec §5)

The spec sets nonce = share id || chunk index. The share id is 16 bytes; AES-GCM and
ChaCha20-Poly1305 nonces are 12 bytes.

**Fix.** The content key is random per share, so the nonce only has to be unique within a
share: nonce = chunk index as a 96-bit big-endian integer. Bind the context in the
associated data instead: AAD = `share_id || chunk_index || is_last || cipher_id`. The
`is_last` flag stops truncation for a receiver that has not yet seen the full hash list.

**Consequence for resume.** A sender that resumes after a kill re-reads the source file and
re-encrypts with the same key and nonce. If the file changed in between, that is nonce reuse
with different plaintext. Rule: the sender persists each ciphertext hash as the chunk is
first produced; on resume a re-encrypted chunk whose hash differs is never sent and the
share fails with `SourceChanged`.

### 2.2 A signed envelope listing every chunk hash blocks first byte (spec §4, §9)

The envelope signature covers `chunk_hashes`, so the sender must read, encrypt and hash the
whole file before it can send anything. For a 10 GB file that is tens of seconds, against a
target of 500 ms tap to first byte.

**Fix.** Split the envelope into two signed parts:

| Part | Contents | Sent |
|---|---|---|
| `ShareHeader` | id, kind, manifest (file name and type, sealed to the recipients), cipher, chunk size, chunk count, recipients with wrapped keys, timestamps, signature | Immediately |
| `ChunkIndex` | share id, ordered chunk hashes, BLAKE3 root over them, signature | When the sender's pipeline finishes |

A recipient holding the content key authenticates each chunk by its AEAD tag and AAD, so it
can start writing before the index arrives, and checks the index at the end. Parties without
the key (relay, CDN, a peer carrying chunks) only serve or accept chunks once the index
exists. Small shares (text, clipboard, sync ops, files under a few chunks) send both parts
together, so nothing changes for them.

### 2.3 Hardware keystores do not hold these key types (spec §5)

The Secure Enclave only supports P-256, and Android hardware-backed Ed25519 and X25519 exist
only on recent API levels. "Private keys live in the platform keystore and are never
exported" cannot be met with Ed25519 and X25519 on every device.

**Fix.** The keystore holds a wrapping key (P-256 in the Secure Enclave, AES in Android
Keystore, DPAPI, Secret Service). The device's Ed25519 and X25519 seeds are generated in the
core, sealed by the keystore, stored sealed in SQLite, and unsealed into zeroizing memory at
start. The foreign `KeyStore` trait becomes `seal(bytes)` / `unseal(bytes)`, not `sign()`.
This also keeps signing off the FFI boundary, which matters for per-receipt signatures.

### 2.4 Cross-share chunk dedup cannot happen (spec §4, §9)

Hashes are over ciphertext and each share has its own random key, so two shares of the same
file never share a chunk. "Skip chunks the receiver already holds" only ever means resume
within one share.

**Fix.** State that plainly. Server storage keys are `shares/{share_id}/{chunk_hash}`, which
also means one sender cannot poison another share's chunks. The server-side `refcount`
becomes "recipients who still need this share" and lives on the share, not per chunk.

### 2.5 Account root of trust is undefined (spec §5)

The server "cannot forge an entry" in a device list only if clients know which key the list
must chain back to. The spec does not say.

**Fix.** A device list is a signed chain: a genesis entry self-signed by the first device,
then add and revoke entries each signed by a device already in the chain. `user_id` =
BLAKE3 of the genesis entry, so a chain for a given `user_id` cannot be forged by the
server. The handle to `user_id` mapping is trust on first use, with an optional QR
comparison between contacts. Losing every device loses the account; say so in the product,
or add a printed recovery key later.

### 2.6 Share-link page cannot use the spec's ciphers natively (spec §7)

Browsers have AES-GCM in WebCrypto but no ChaCha20-Poly1305 and no BLAKE3.

**Fix.** Compile `crates/crypto` to WebAssembly for `apps/web-link`, so the page runs the
same verification and decryption code as the apps. Link shares are capped lower than 10 GB
(default 2 GB) because the browser has to stream to disk.

### Smaller notes

- A wrapped key is 80 bytes with HPKE (32-byte encapsulated key plus 48 bytes of
  ciphertext), not 48. Fifty recipients with three devices each is 12 KB; still fine.
- The 6-digit pairing code must be a short authentication string over a commit-then-reveal
  key exchange, otherwise an attacker in the middle can search for a matching code.
- The client schema has no place for the envelope or per-chunk progress. Section 5 adds it.

## 3. Open decisions, resolved

| Decision (spec §14) | Choice | Reason |
|---|---|---|
| P2P stack | `iroh`, confirmed by a one-week spike inside WP-05 | It already provides hole punching, relay fallback and direct-path upgrade on one connection, which is most of route racing. Fall back to `quinn` plus own relay if the spike fails a gate below. |
| First client | A CLI (`crates/cli`), then Android | This machine has Rust and Docker but no Android SDK. A CLI proves phase 1 end to end, becomes the benchmark and device-matrix driver, and costs a few days. |
| First native app | Android (spec default) | Sideloading; and WP-07's bindings are exercised by Kotlin first. |
| CRDT library | `automerge` (spec default) | Adopted in phase 7 (`crates/sync`, ADR 0012). |
| Relay hosting | Own containers from phase 2 (spec default) | Running the relay locally in Docker is needed for integration tests anyway. |
| Limits | Spec defaults, in server config | No code depends on the values. |

Spike gates for `iroh`: LAN transfer meets 400 Mbit/s between two laptops; the endpoint
accepts our device-certified key as its identity; the relay can be self-hosted and
rate-limited; it builds for all six targets. If `iroh` is adopted, the LAN, P2P and relay
rows of the transport catalogue become one adapter with three discovery mechanisms, and
the core races that adapter against native radios and the mailbox.

Further choices the spec leaves implicit:

| Area | Choice |
|---|---|
| Async runtime | One `tokio` multi-thread runtime owned by `core`; `rayon` for hash and encrypt only |
| Client SQLite | `rusqlite` with bundled SQLite, one writer thread, WAL |
| Server Postgres | `sqlx`, compile-time checked queries, one schema per module |
| TLS | `rustls` with the `aws-lc-rs` provider, client and server |
| Wire encoding | `postcard` for binary frames, `serde_json` for the HTTP API, both from `proto` types |
| Transport identity | A third per-device key for QUIC, certified in the device list entry, so the signing key is never handed to the network stack |
| Object storage | S3 API; MinIO locally and in tests |
| Server auth | Sign a server challenge with the device key, receive a 15-minute token; no passwords anywhere |

## 4. Transfer protocol

The spec defines the envelope but not what goes over a connection. This is the protocol
`core` speaks over any `Transport`.

### Connection model

A transport yields a `Connection` that can open one or more reliable ordered streams.
QUIC maps streams directly. Wi-Fi Direct and hotspot links carry IP, so they run QUIC too.
Multipeer and BLE give a single byte stream; the protocol works over one stream, and a
Noise handshake keyed by the device keys authenticates it, since there is no TLS.

Stream 0 is control. Other streams carry chunk data.

### Messages (control stream, `postcard`, each with `version: u16`)

| Message | Direction | Purpose |
|---|---|---|
| `Hello` | Both | Protocol version, device id, capabilities |
| `Offer { header }` | Sender to receiver | Signed `ShareHeader` |
| `Accept { share_id, have: Bitmap }` / `Decline` | Receiver to sender | Start or resume; bitmap of chunks already held |
| `Want { share_id, ranges }` | Receiver to sender | Pull a set of chunk ranges on this connection |
| `Index { chunk_index }` | Sender to receiver | Signed `ChunkIndex` when ready |
| `Receipt { signed }` | Receiver to sender | Delivered, downloaded or declined |
| `Cancel { share_id, reason }` | Both | Unsend or abort |

Data streams carry `ChunkFrame { share_id, index, len }` followed by ciphertext.

### Why receiver-driven

The receiver owns a persisted bitmap per share and decides which source serves which
range. That gives, with no extra mechanism:

- **Resume after kill.** On restart the receiver sends `Accept` with its bitmap.
- **Route upgrade.** When a faster connection appears, the receiver sends its next `Want`
  there and lets the old connection drain. This is the "takes over at the next chunk
  boundary" rule in spec §6.
- **Multi-source.** The mailbox is just another source: an HTTP adapter that turns `Want`
  into presigned GETs. LAN peers holding the same share are a third.
- **Mixed groups.** Each recipient pulls from whatever it can reach.

### Sender pipeline

`read (file descriptor) -> rayon: encrypt + hash -> bounded channel (depth 8) -> N streams`,
as in spec §9. The sender persists `(index, ciphertext_hash)` as each chunk is produced
and emits `Index` when the last one is done. It does not keep ciphertext on disk for live
routes; for the mailbox on iOS it stages ciphertext files so a background `URLSession` can
upload them after the app is suspended. That needs one more foreign trait,
`BackgroundUploader`, added in phase 4.

## 5. Client state

Additions to the client schema in spec §4:

| Table | Key columns | Purpose |
|---|---|---|
| `shares` | share_id, role (sent, received), header_blob, index_blob, sealed_content_key, source_ref, state | The envelope and key for every share this device knows |
| `share_chunks` | share_id, bitmap_blob, ciphertext_hashes_blob | Receiver progress; sender's produced hashes |
| `device_chain` | user_id, seq, entry_blob | Verified device-list chains, replacing `device_list_json` |

Outbox state machine, one row per `(share_id, recipient_id)`:

```
queued -> connecting -> sending -> awaiting_receipt -> done
   ^          |            |
   +--backoff-+------------+        any state -> revoked | failed(reason)
```

Transitions are pure functions in `store`, tested with `proptest`. Every transition is one
SQLite transaction, so a kill at any point leaves a row the engine can pick up.

## 6. Build sequence

The spec's work packages and phases stand. This section orders the work inside them and
adds three packages: WP-00 (ADRs), WP-06a (simulator first) and WP-07a (CLI).

### Phase 1, in order

| Step | Package | Output | Done when |
|---|---|---|---|
| 1 | WP-00 | ADRs for 2.1 to 2.6 and section 3; spec edited | Merged |
| 2 | WP-01 | Workspace, empty crates, CI, `xtask`, cross-compile canary | A crate linking `aws-lc-rs`, `rusqlite` and the QUIC stack builds for all six targets in CI |
| 3 | WP-02 | `proto`: header, index, wire messages, API DTOs | Round-trip and fuzz-seed property tests pass |
| 4 | WP-03, WP-04, WP-06a in parallel | `crypto`; `store`; in-memory `Transport` and `core::sim` skeleton | Each crate's unit tests pass |
| 5 | WP-06 | Share engine against in-memory adapters | Sim: 2 to 20 cores, drops, partitions, kill mid-transfer, all converge on fixed seeds |
| 6 | WP-05 | LAN transport, `iroh` spike, QUIC tuning | Two processes transfer over loopback and over real Wi-Fi |
| 7 | WP-07a | `sharely` CLI: `send`, `receive`, `peers`, `bench` | 1 GB over LAN between two machines; `kill -9` mid-transfer then resume; benchmark baseline stored |
| 8 | WP-07 | UniFFI facade, Kotlin bindings | Bindings generated in CI and checked for drift |
| 9 | WP-08 | Android app | Phase 1 exit criteria on two phones |

The canary in step 2 exists because the cross-compile toolchain (NDK, cmake for `aws-lc-rs`,
Windows and Apple targets) is where a week disappears if it is left until WP-07.

Steps 3 to 7 need nothing that is not on a Linux laptop. The server packages (WP-09, WP-10)
depend only on WP-02 and can run alongside steps 4 to 9.

### Parallel lanes for agents

```
WP-00 -> WP-01 -> WP-02 -+-> WP-03 crypto ---+
                         +-> WP-04 store ----+-> WP-06 engine -> WP-05 LAN -> WP-07a CLI -> WP-07 FFI -> WP-08 Android
                         +-> WP-06a sim -----+
                         +-> WP-09 server core -> WP-10 relay            (joins at WP-11)
```

One agent per lane, one crate per lane, as the spec's working agreements require. WP-00
through WP-02 are done serially by one owner because every other package compiles
against them.

### Phases 2 to 8

Unchanged from the spec, with these adjustments:

- **Phase 2.** If `iroh` passed the spike, WP-10 is deployment and rate limiting of its
  relay plus our signaling for presence, not a custom forwarder.
- **Phase 3.** Recommended: saved groups are named recipient lists using per-device
  wrapping. MLS (`openmls`) moves after the private beta. Per-device wrapping already
  covers 50 recipients at 12 KB, removal takes effect on the next share because each share
  has a fresh key, and MLS brings a delivery-ordering service and its own state machine,
  which is a lot to carry before there are users. This changes a phase 3 exit criterion, so
  it needs a decision.
- **Phase 4.** Add `BackgroundUploader` and build `crypto` for WebAssembly for the link page.
- **Phase 5.** Add the Noise handshake for single-stream radios.
- **Phases 4 and 8.** Paid plans: entitlements and limit enforcement in phase 4, payment
  providers and the Plan screen in phase 8 (section 9).

## 7. Verification

The spec's test layers stand. What makes them practical early:

- `core::sim` uses a virtual clock and a seeded scheduler, so a failing seed replays
  exactly. Every bug found on real devices gets a sim scenario before the fix.
- The CLI's `bench` command is the transfer benchmark; CI runs it over loopback with
  `tc netem` profiles for LAN, P2P and relay. Loopback numbers gate regressions; the
  400 Mbit/s Wi-Fi 6 target is checked by hand on two laptops per release until there is a
  device farm.
- Integration tests run the real `server` with Postgres and MinIO under `testcontainers`.
- Fuzz targets from day one for the two parsers that take untrusted input: wire frames and
  the header and index decoders.

## 8. Risks

| Risk | Where it bites | Mitigation |
|---|---|---|
| Cross-compiling native dependencies | WP-01, WP-07 | Canary crate in CI in step 2 |
| C# bindings lag UniFFI releases and features | WP-07, WP-19 | Check what `uniffi-bindgen-cs` supports (async, foreign traits) before pinning the UniFFI version in WP-01 |
| iOS suspends background transfers | WP-08, WP-18, phase 4 | Staged ciphertext plus background `URLSession`; live routes only while foregrounded |
| iOS loses access to a picked file after relaunch | Resume on iOS | Security-scoped bookmark, or copy into the app container below a size limit |
| Android to iPhone hotspot flow is fragile | Phase 5 | Treat as best effort; the mailbox is the fallback |
| App store rejects the purchase flow or takes its commission | WP-23, launch | Use in-app purchase on mobile from the start; price with the store cut in mind; no links to cheaper web checkout unless the store's rules for that region allow it |
| Card provider unavailable in the business's country; sales tax | WP-22 | `PaymentProvider` trait; choose the provider or a merchant of record before WP-22 starts |
| Home-made protocol crypto | Everything | Sections 2.1 to 2.5 go to the external reviewer as a written protocol spec before phase 4, not at launch |

## 9. Payments and plans

Payments means paid plans: subscriptions that raise limits. Sending money between users
is out of scope. The spec already says limits are "configurable per plan" (spec §7)
and lists pricing limits as open (spec §14); this section is the system behind that.

### What is paid

Only things that cost server resources are gated. Transfers that never touch our servers
(LAN, native radios) are free and unlimited on every plan: the server cannot meter them,
and gating them in the client would be a rule the user can patch out.

| Limit | Free (default) | Paid (default) | Enforced by |
|---|---|---|---|
| Mailbox share size | 2 GB | 10 GB | `shares` on `POST /shares` |
| Mailbox quota | 5 GB | 50 GB | `mailbox` |
| Share expiry | 7 days | 30 days | `shares` |
| Recipients per share | 10 | 50 | `shares` |
| Share links | 3 active, 2 GB | Unlimited, 10 GB | `links` |
| Relay forwarding | Rate-limited | Full speed | `relay`, from a claim in the access token |

Values live in a `plans` table, not in code. Numbers are placeholders for a pricing
decision.

### Providers

App store rules require in-app purchase for digital subscriptions bought inside a mobile
app, so there are three purchase paths feeding one entitlement:

| Where the user buys | Provider | Purchase UI | Server learns via |
|---|---|---|---|
| iOS, macOS (App Store build) | StoreKit 2 | Native, in the Swift app | App Store Server Notifications, plus the transaction the app submits |
| Android | Play Billing | Native, in the Kotlin app | Play real-time developer notifications, plus the purchase token the app submits |
| Windows, Linux, web | Hosted checkout page (Stripe Checkout or equivalent) | Browser, opened by the app | Provider webhooks |

Card details are never typed into or seen by our apps or servers: the stores handle their
own, and the desktop path uses the provider's hosted page. The card provider is Stripe
(`crates/server/src/payments/stripe.rs`); each provider is its own module under
`payments/`, sharing one subscription lifecycle (`payments/lifecycle.rs`), so another
card provider or a merchant of record can be added beside it if Stripe does not suit
where the business is registered.

### Server: `billing` module

A seventh domain module in `server`, following the same rules as the others (own schema,
public trait, side effects through `outbox_events`).

| Table | Key columns | Purpose |
|---|---|---|
| `plans` | id, limits_json, active | Limit sets |
| `products` | provider, product_id, plan_id | Maps a store or checkout product to a plan |
| `subscriptions` | id, user_id, provider, provider_ref, plan_id, state, period_end | One row per provider subscription |
| `entitlements` | user_id, plan_id, valid_until, source_subscription | The single answer to "what plan is this user on" |
| `provider_events` | provider, event_id, payload, processed_at | Raw notifications; unique on (provider, event_id) for idempotency |

Public trait: `EntitlementService::limits_for(user) -> Limits`. `shares`, `mailbox` and
`links` call it instead of reading constants. It is introduced in WP-13 returning the free
plan for everyone, so enforcement paths exist before any payment code does.

| Method and path | Purpose |
|---|---|
| `GET /billing/plans` | Plans and limits for display |
| `GET /billing/purchase-options` | What this server sells and through which provider, with the account token a store purchase must carry |
| `GET /billing/entitlement` | Current plan, limits, `valid_until`, signed by the server |
| `GET /v1/usage` | What the account uses of each server allowance (mailbox bytes, active links, kept-file bytes) against its plan |
| `POST /billing/purchases` | App submits a store transaction or purchase token; server verifies it with the store and updates the entitlement |
| `POST /billing/checkout-session` | Desktop: returns a hosted checkout URL |
| `POST /billing/portal-session` | Desktop: returns the provider's manage-subscription URL |
| `POST /webhooks/{provider}` | Signed notifications from Apple, Google and the card provider |

Rules:

- **Linking a purchase to an account.** Every purchase carries an opaque per-user UUID
  (`appAccountToken` on StoreKit, the obfuscated account id on Play, the client reference
  on checkout). The server never needs an email; the provider collects one for its own
  receipts and we store only the provider's customer reference.
- **Webhooks are the source of truth.** The handler verifies the signature, inserts into
  `provider_events`, and returns. A worker job applies the event to `subscriptions` and
  `entitlements` in one transaction and writes `entitlement.changed` to `outbox_events`.
  Replays and out-of-order delivery are harmless because of the unique key and because
  state is recomputed from the provider's current status, not from the event alone.
- **Reconciliation.** A daily worker job re-fetches every active subscription from its
  provider and corrects drift from missed notifications.
- **Downgrade.** When a plan lapses (expiry, refund, chargeback) nothing is deleted.
  Existing shares live out their expiry; new mailbox shares and links are refused while
  the user is over the free quota. A grace period follows `valid_until` to cover billing
  retries.
- **Two stores at once.** If a user subscribes on both phone platforms, the entitlement
  takes the higher plan and the app warns them; refunds are handled by each store.

### Client

- The core caches the signed entitlement in SQLite and emits `EntitlementChanged`. It
  uses the cached limits to tell the user before a share would be refused, but the server
  decides. Offline, the cached entitlement is trusted until `valid_until` plus the grace
  period.
- Additions to the `ffi` contract: `get_entitlement()`, `submit_purchase(provider, token)`
  and `checkout_url()` / `manage_url()`. Purchase screens are native OS integration, like
  the share sheet: the app runs StoreKit or Play Billing and hands the resulting token to
  the core, which makes the network call. This keeps the "no direct network calls from
  apps" rule intact.
- One new screen: Plan (current plan, usage against quota, upgrade, restore purchases,
  manage). Upgrade prompts appear where a limit is hit.

### Privacy

Payment adds the first personal data the server can link to an account: a provider
customer reference and, at the provider, a name, email and card. Content stays end-to-end
encrypted and unaffected. Billing data is confined to the `billing` schema, and logs never
contain provider payloads.

### Work packages

| Package | Scope | Crate or folder | Depends on | Phase |
|---|---|---|---|---|
| WP-21 Entitlements | `plans`, `entitlements`, `limits_for`, enforcement in `shares` / `mailbox` / `links`, relay token claim, core cache and event | `crates/server`, `crates/core`, `crates/ffi` | WP-13 | 4 |
| WP-22 Card checkout | `PaymentProvider` trait, hosted checkout and portal, webhook intake, apply and reconcile jobs | `crates/server` | WP-21 | 8 |
| WP-23 Store purchases | StoreKit 2 and Play Billing flows, `POST /billing/purchases` verification, store notifications | `apps/apple`, `apps/android`, `crates/server` | WP-21 | 8 |
| WP-24 Plan screen | Plan, usage and upgrade UI on every app | `apps/*` | WP-22, WP-23 | 8 |

WP-21 lands with the mailbox so the private beta already runs on the free plan's limits.
The payment providers come in phase 8: nothing is sold during the private beta, and store
review of in-app purchases is tied to the public release anyway.

### Testing

- Provider test modes only (StoreKit testing in Xcode, Play licence testers, the card
  provider's sandbox) until launch.
- Recorded webhook fixtures replayed in integration tests: duplicates, out-of-order
  renew and cancel, refund, chargeback, each asserting the final entitlement.
- A sim scenario for a plan lapsing while a device is offline with queued mailbox shares.

## 10. This machine

Present: Rust 1.100, Docker, Postgres client, Node, JDK. Missing for later steps: `cmake`
and `clang` (needed by `aws-lc-rs`, step 2), the Android SDK and NDK (step 8), GTK4
development headers (phase 8). The directory is not yet a git repository.

## 11. Launch readiness

Launch is a release gate, not a feature phase. It is complete only when all of the following
pass:

- strict formatting, clippy, workspace tests and platform binding checks pass in CI;
- a 1 GiB encryption/hash benchmark passes a 50 MiB/s loopback CI gate;
- Android and iOS release builds use no unrestricted backup or cleartext transport;
- the protocol and device-chain documents receive external cryptographic review using
  `docs/external-security-review.md` and the handoff package in `docs/security/`;
- 1 GB LAN transfer and kill/resume pass; payment sandbox and provider reconciliation
  fixtures pass, and recorded fixtures exist for renew, cancel, refund and chargeback;
- store review materials and privacy disclosures pass review; the Android signing
  package in `docs/release/ANDROID_SIGNING.md` and the release checklist are complete;
- real-device matrix results are recorded and regressions found on devices are replayed in
  `core::sim`; use `docs/release/DEVICE_MATRIX.md` and
  `docs/release/device-results/` for evidence.
- final launch status is maintained in `docs/release/LAUNCH_AUDIT.md`.
- external iOS, device, provider and signing execution is tracked in
  `docs/release/EXTERNAL_EXECUTION.md`.
