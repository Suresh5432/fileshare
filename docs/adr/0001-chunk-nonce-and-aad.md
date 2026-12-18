# ADR-0001: Chunk nonce and authenticated context

The nonce is the 96-bit big-endian chunk index. It is unique within a random per-share content
key. Associated data is `share_id || chunk_index || is_last || cipher_id`.

Resume re-reads and re-encrypts source chunks. The sender persists the first ciphertext hash
for each chunk; a changed source that produces a different hash must be reported as
`SourceChanged` and never transmitted.
