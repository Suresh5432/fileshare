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
- `ffi`: UniFFI facade for Kotlin and other native clients
- `server`: Axum service bootstrap, PostgreSQL migrations, and health endpoints

## Build and test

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

The Android app is in `apps/android`. Build the Rust JNI libraries first, then build the APK
with Gradle:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk
scripts/build-android-native.sh
cd apps/android
gradle assembleDebug
```

The current app prepares share metadata for a picked file. Live peer discovery and transfer
controls are not yet wired into the Android UI.

## Server

The server requires PostgreSQL and applies its migrations at startup:

```sh
DATABASE_URL=postgres://sharely:sharely@localhost/sharely \
  cargo run -p sharely-server
```

`GET /healthz` is a liveness check; `GET /readyz` also checks the database connection.
