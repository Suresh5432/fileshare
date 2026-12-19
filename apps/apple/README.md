# Apple app

Swift bindings are generated from the UniFFI facade:

```sh
cargo build -p sharely-ffi
cargo run -p sharely-ffi --bin uniffi-bindgen -- generate \
  --library target/debug/libsharely_ffi.so \
  --language swift --no-format --out-dir bindings/swift
```

Build `libsharely_ffi.dylib` for Apple targets and package it as an XCFramework
before opening the iOS or macOS app. Apple-specific keychain sealing, document
pickers, background URL sessions, and StoreKit purchase flows remain platform work.

## iOS project

The `Sharely.xcodeproj` project is the iOS application shell. Open it on macOS,
build the Rust XCFramework, and verify that it is present at:

```text
apps/apple/Frameworks/SharelyFFI.xcframework
```

Build the XCFramework from the repository root:

```sh
scripts/build-apple-xcframework.sh
```

The script requires macOS and Apple Rust targets. It packages the generated Swift
bindings and headers with `xcodebuild -create-xcframework`.

The app shell provides file selection, peer discovery, send/receive controls,
entitlement display and private received-file storage. Full keychain sealing,
background transfer, StoreKit and signed-launch integration remain external
execution work.

## External iOS launch execution

Before launch, use `docs/release/EXTERNAL_EXECUTION.md` and:

1. create an Xcode project/workspace for the iOS app;
2. build `libsharely_ffi.dylib` or XCFramework for Apple targets;
3. archive with a provisioning profile and release signing;
4. test on physical iPhone and iPad devices;
5. record results under `docs/release/device-results/`.
