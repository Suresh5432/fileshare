# Apple app

Swift bindings are generated from the UniFFI facade:

```sh
cargo build -p sharely-ffi
cargo run -p sharely-ffi --bin uniffi-bindgen -- generate \
  --library target/debug/libsharely_ffi.so \
  --language swift --no-format --out-dir bindings/swift
```

Build `libsharely_ffi.a` for Apple targets and package it as an XCFramework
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

The app has four tabs: Home (choose files, send, receive, recent transfers), Chats, People, and
Me, which leads to the history, synced folders, notes, clipboard sync, share links, devices,
account and settings. Sending and receiving cover the tabs until they are closed
(`Navigator.swift` knows where the user is, `Outgoing.swift` sends file after file). Received files are offered through the share sheet. CI
builds the app for the simulator (`xcodebuild -target Sharely -sdk iphonesimulator`). Full keychain sealing,
background transfer, StoreKit and signed-launch integration remain external
execution work.

`Theme.swift` holds the colours, light and dark with the system, and the buttons; `Parts.swift`
the cards and rows that the screens are made of. The Android app has the same in `Theme.kt` and
`Parts.kt`.

## Share extension

`ShareExtension` is its own target and program. It copies shared files into the app group
`group.dev.sharely.ios`, and the app offers them for sending (`SharedFolder.swift`, built
into both). Both bundle ids, `dev.sharely.ios` and `dev.sharely.ios.share`, need that
group in their provisioning profiles; Xcode adds it with automatic signing.

## Background work and push

`BackgroundWork.swift` runs after a push and in the two `BGTaskScheduler` tasks listed in
`Info.plist`. Push needs the Push Notifications capability on `dev.sharely.ios` (the
entitlement is in place) and `SHARELY_APNS_*` on the server, with
`SHARELY_APNS_SANDBOX=1` for builds run from Xcode. The simulator build in CI is unsigned,
so none of this runs there. To try a task on a device, pause the app in Xcode's debugger and enter
`e -l objc -- (void)[[BGTaskScheduler sharedScheduler] _simulateLaunchForTaskWithIdentifier:@"dev.sharely.ios.refresh"]`.

## External iOS launch execution

Before launch, use `docs/release/EXTERNAL_EXECUTION.md` and:

1. create an Xcode project/workspace for the iOS app;
2. build the XCFramework with `scripts/build-apple-xcframework.sh`;
3. archive with a provisioning profile and release signing;
4. test on physical iPhone and iPad devices;
5. record results under `docs/release/device-results/`.
