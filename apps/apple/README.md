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
