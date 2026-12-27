# Sharely

Sharely is a Rust cross-device file sharing system. This repository contains the
greenfield Phase 1 workspace described in `docs/build-design.md`.

## Workspace

- `proto`: wire messages, envelope types and receiver bitmap
- `crypto`: ChaCha20-Poly1305 chunks, BLAKE3 hashes and 96-bit chunk nonce
- `store`: bundled SQLite WAL persistence
- `transport`: transport and in-memory connection adapters
- `core`: share engine and resume state
- `cli`: `sharely send`, `receive`, `peers` and `bench`
- `net`: blocking client for the server API (accounts, device sign-in and pairing, entitlements, mailbox, share links, clipboard and document sync)
- `ffi`: UniFFI facade for Kotlin and other native clients
- `server`: Axum service bootstrap, PostgreSQL migrations, and health endpoints

Saved recipient groups can contain up to 50 unique devices. The core and UniFFI
facade provide create, list, and delete operations; named groups are persisted in
the client SQLite database and remain local to that device.

Phase 4 adds a free-plan entitlement cache in SQLite, entitlements APIs on the
server, and WebAssembly exports for chunk verification/decryption in link shares.

## Cross-platform app targets

CI builds the Rust workspace on Linux, Windows, and macOS. Apple Swift bindings
are generated under `bindings/swift`; Android Kotlin bindings remain under
`bindings/kotlin`. The macOS and Windows app is in `apps/desktop`. Other platform
shells live in `apps/apple` and `apps/linux`; all depend on the same core facade.

The Iroh transport path is opt-in. `IrohTransport` and `AsyncConnection` integrate with
`ShareEngine`'s async file send/receive methods, and the CLI supports it with `--iroh`.
Android FFI still uses TCP. Run `cargo test -p sharely --features iroh-transport` to verify
the CLI build and `cargo test -p sharely-core --features iroh-transport` for a loopback file
transfer. The default endpoint uses Iroh's N0 relay service; the core integration test uses
direct addresses. Iroh's generated endpoint key is not linked to Sharely's device identity,
and self-hosted relay configuration and cross-platform builds have not been validated.

## Build and test
The transport crate also provides UDP LAN discovery on port `46821`:

- Peers advertise a 16-byte device ID and TCP transfer port.
- Clients broadcast a discovery probe and receive peer responses.
- TCP connections support read/write timeouts and peer-address inspection.
- `NoiseServer` and `NoiseConnection` provide mutually authenticated
  `Noise_XX_25519_ChaChaPoly_BLAKE2s` single-stream transport for radios.

```sh
cargo fmt --all -- --check
cargo test --workspace
```

## CLI

```sh
echo "hello" >/tmp/share.txt
cargo run -p sharely -- send /tmp/share.txt --chunk-size 1024
cargo run -p sharely -- bench --bytes 1048576
```

For an Iroh transfer, start a receiver and use its printed endpoint ID as the peer:

```sh
cargo run -p sharely --features iroh-transport -- listen --iroh --output /tmp/received.txt
cargo run -p sharely --features iroh-transport -- send /tmp/share.txt --iroh --peer <endpoint-id>
```

The CLI still uses TCP unless `--iroh` is supplied. Iroh CLI transfers are experimental and
do not yet authenticate endpoint IDs against Sharely device identities.

## Kotlin bindings

The UniFFI facade exposes `SharelyClient` for creating file-share metadata and querying
missing chunk ranges. Regenerate the checked-in Kotlin bindings with:

```sh
cargo build -p sharely-ffi
cargo run -p sharely-ffi --bin uniffi-bindgen -- generate \
  --library target/debug/libsharely_ffi.so \
  --language kotlin --no-format --out-dir bindings/kotlin
```

## Android app

The Android app is in `apps/android`. On the same local network, one device can start
receiving while the other discovers it and sends a picked file. Received files are saved in
the app's private `received` directory. Keep the receiver app open during a transfer. Build
the Rust JNI libraries first, then build the APK with Gradle:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk
scripts/build-android-native.sh
cd apps/android
./gradlew assembleDebug
```

To try the app on a phone without building it, open a run of the `android` workflow on
GitHub and download `sharely-android-test`. It is a debug build for testing, set to the
server in the repository variable `SHARELY_DEFAULT_SERVER`.

See `docs/android-transfers.md` for the transfer flow and current security limitations.

Release and store materials are maintained under `docs/release/`, including listing,
privacy disclosures, Android signing and the release checklist.
Work still to be built before a Play Store, web, macOS or Windows release is listed in
`docs/release/REMAINING_WORK.md`.

## Server

Post-launch deployment and incident procedures are in `docs/operations/`.

The server requires PostgreSQL and applies its migrations at startup:

```sh
DATABASE_URL=postgres://sharely:sharely@localhost/sharely \
  cargo run -p sharely-server
```

Register this device's account with a running server and print its plan:

```sh
cargo run -p sharely -- account create --server http://127.0.0.1:8080
cargo run -p sharely -- account show --server http://127.0.0.1:8080
```

The server URL must be `https`; plain `http` is accepted only for localhost.

Send a file through the server mailbox to a saved contact who need not be online,
then list and receive it on their device:

```sh
cargo run -p sharely -- mailbox send report.pdf --to bob --server https://api.example.org
cargo run -p sharely -- mailbox inbox --server https://api.example.org
cargo run -p sharely -- mailbox receive <share-id> --output ~/Downloads --server https://api.example.org
```

Make a share link anyone can open in a browser, and open one from the command line:

```sh
cargo run -p sharely -- link create report.pdf --max-downloads 5 --server https://api.example.org
cargo run -p sharely -- link open 'https://api.example.org/l/<id>#k=…&n=…' --output ~/Downloads
```

Add a second device to the account, then sync the clipboard and notes between them
(each command takes `--server` and `--database`):

```sh
sharely account join-request --user-id <id>   # on the new device; prints a request
sharely account approve '<request>'            # on a device in the account; compare fingerprints
sharely account join --user-id <id>            # on the new device
sharely account revoke <device-id>             # remove a lost device
sharely clipboard on && sharely clipboard copy "hello"
sharely clipboard paste --wait 20              # on the other device
sharely docs new-note "Plans" && sharely docs sync
```

`GET /healthz` is a liveness check; `GET /readyz` also checks the database connection.
`GET /metrics` exposes dependency-free Prometheus text for HTTP and readiness counters.

The private-beta mailbox API stores encrypted chunks under a share ID:

- `PUT /v1/mailbox/shares/{share_id}` creates an expiring share.
- `GET /v1/mailbox/shares/{share_id}` returns share metadata.
- `DELETE /v1/mailbox/shares/{share_id}` removes a share and its chunks.
- `PUT /v1/mailbox/shares/{share_id}/chunks/{chunk_index}` uploads ciphertext.
- `GET /v1/mailbox/shares/{share_id}/chunks/{chunk_index}` downloads ciphertext.

## Payments

Phase 8 provides provider-neutral purchase and subscription scaffolding:

- `POST /billing/purchases` submits a provider purchase token.
- `POST /billing/checkout-session` returns a hosted checkout URL.
- `POST /billing/portal-session` returns a subscription portal URL.
- `POST /webhooks/{provider}` accepts idempotent provider events.
- Recorded sandbox fixtures cover renew, cancel, refund and chargeback reconciliation.

StoreKit, Play Billing, and hosted checkout integrations are provider adapters;
private-beta builds use test tokens and sandbox providers only.

For a local container deployment with PostgreSQL:

```sh
docker compose up --build
curl http://localhost:8080/healthz
```

The relay signaling API uses 16-byte device IDs encoded as lowercase 32-character hex:

- `PUT /v1/presence/{device_id}` registers relay and direct endpoints.
- `GET /v1/presence/{device_id}` resolves a live presence record.
- `DELETE /v1/presence/{device_id}` removes presence.
- `POST /v1/signals/{device_id}` queues a blind signaling payload.
- `GET /v1/signals/{device_id}` polls queued payloads.
- `DELETE /v1/signals/{device_id}/{signal_id}` acknowledges a delivered payload.
