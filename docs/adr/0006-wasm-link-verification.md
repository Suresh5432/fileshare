# ADR-0006: WebAssembly link verification

The web link application compiles `crates/crypto` to WebAssembly so browser verification and
decryption share the same implementation. Link shares default to a 2 GB size limit.
