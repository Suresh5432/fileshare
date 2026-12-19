# ADR-0006: WebAssembly link verification

The web link application compiles `crates/crypto` to WebAssembly so browser verification and
decryption share the same implementation. Link shares default to a 2 GB size limit.

## Implementation notes (share links)

- `crates/link-wasm` wraps `crypto::encrypt_chunk_with` / `decrypt_chunk_with` as plain
  C-ABI exports. The page instantiates it with `WebAssembly.instantiate`; the module's
  only imports are wasm-bindgen hooks pulled in by `crates/crypto`'s own wasm exports,
  which these functions never call, so the page stubs them to throw.
- A link's file is encrypted under a fresh key with the link id as the share id, so every
  chunk is bound to its link, its index and whether it is last. Reordering, dropping the
  last chunk, or swapping in another link's chunks fails authentication.
- The key and file name travel only in the URL fragment. The server stores ciphertext,
  sizes and counts: `link_shares`, `link_chunks` (migration 0009).
- Links count against the plan's `active_share_links` and `link_share_bytes`, may set
  `max_downloads` (counted when a download fetches chunk 0), and are deleted on revoke
  or expiry.
- There is no signature on link contents: whoever holds the link can read the file, and
  AEAD under the link key already proves the chunks came from whoever made the link.
