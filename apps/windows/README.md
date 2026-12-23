# Windows app

The Rust core and UniFFI facade target Windows. Build the CLI and FFI library on
Windows before integrating a native shell:

```powershell
cargo build -p sharely
cargo build -p sharely-ffi
```

The device's key is sealed with the Windows Data Protection API (`crates/keystore`,
ADR 0003). The CLI already uses it, and a native shell should too: its database then
opens only for the Windows user who made it, normally only on the same PC. A database
an earlier CLI made is sealed the first time it is opened, and older builds can no
longer open it.
