# Sharely web link

The browser link client will compile `crates/crypto` to `wasm32-unknown-unknown`.
Its verification and decryption exports are in `crypto::wasm_merkle_root` and
`crypto::wasm_decrypt_chunk`. Link shares are capped at 2 GB by default.
