# Windows app

The Rust core and UniFFI facade target Windows. Build the CLI and FFI library on
Windows before integrating a native shell:

```powershell
cargo build -p sharely
cargo build -p sharely-ffi
```

The native shell should use the generated UniFFI bindings and the Windows
Secret Service-compatible key sealing implementation.
