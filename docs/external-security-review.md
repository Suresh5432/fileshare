# External cryptographic security review package

## Purpose

This document packages Sharely's protocol decisions for independent cryptographic review
before public launch. Passing this review is a release gate. Completion of this document
does not itself constitute a review.

## Reviewer scope

The reviewer should assess:

- cryptographic key separation and device identity;
- nonce construction and associated authenticated context;
- signature and envelope design;
- chunk authenticity and source-change handling;
- account device-chain verification;
- transport authentication;
- HPKE recipient wrapping;
- WebAssembly parity with native cryptography;
- downgrade, rollback, replay and denial-of-service risks.

## System boundaries

The server is blind. It stores relay presence, signaling payloads and ciphertext, but is not
trusted with content keys or plaintext. Native peers are authenticated where the LAN
transport and radio adapters implement device identity. The link and mailbox fallback are
encrypted at the application layer.

## Cryptographic assets

| Asset | Lifetime | Storage | Notes |
|---|---|---|---|
| Per-share content key | One share | Sealed in share recipient entries | Random; never sent as plaintext to the blind server |
| Per-chunk nonce | One chunk in one share | Derived, not stored | 96-bit big-endian chunk index |
| Ed25519 signing seed | Device lifetime | Core-generated, sealed in platform storage | Signs ShareHeader, ChunkIndex and account-chain entries |
| X25519 key seed | Device lifetime | Core-generated, sealed in platform storage | Recipient/device key wrapping |
| QUIC transport key | Per device | Core; separate from signing key | Certified in the device-chain entry |
| Keystore wrapping key | Platform lifetime | Secure Enclave, Android Keystore or OS keystore | Unavailable to Sharely core export |

## Protocol invariants

1. A random content key is created independently for every share.
2. Chunk nonce is `uint96_big_endian(chunk_index)`.
3. AEAD associated data is `share_id || chunk_index || is_last || cipher_id`.
4. `ShareHeader` and `ChunkIndex` are separate signed structures.
5. `ShareHeader` is usable for the recipient to begin transfer before all chunk hashes exist.
6. The recipient verifies AEAD tags and only then writes plaintext.
7. ChunkIndex completion verifies the ordered ciphertext hashes and BLAKE3 Merkle root.
8. The sender persists the first ciphertext hash per chunk for resume.
9. A source change that changes a persisted ciphertext hash fails with `SourceChanged`.
10. Ciphertext is stored under `shares/{share_id}/{chunk_hash}` and is not reusable across
   shares.
11. Recipient wrapping uses HPKE with an 80-byte result: 32-byte encapsulated key and
   48-byte ciphertext.
12. Device-list additions and revocations are links in a signature chain rooted at a
   self-signed genesis entry.
13. The account ID is the BLAKE3 hash of the canonical genesis entry.

## Data structures

### ShareHeader

The header identifies the share and recipient set and includes:

- share ID;
- share kind and manifest;
- cipher ID;
- chunk size and chunk count;
- recipient entries containing wrapped content keys;
- timestamps;
- sender signature.

The sender transmits the header before the ChunkIndex for large shares.

### ChunkIndex

The index contains:

- share ID;
- ordered chunk ciphertext hashes;
- BLAKE3 Merkle root;
- sender signature.

### Control messages

Stream 0 carries postcard-encoded `Hello`, `Offer`, `Accept`, `Want`, `Index`, `Receipt`
and `Cancel` messages. Data streams carry `ChunkFrame` followed by ciphertext.

## Device chain

The genesis entry is self-signed by the first device. Every add/revoke entry must be signed
by a key already authorized in the chain. The chain is verified by canonical entry encoding
and sequence order. The `user_id` is the hash of genesis, and a handle-to-account mapping
uses trust-on-first-use with optional QR comparison.

Review questions:

- Does canonical encoding prevent equivalent-history ambiguity?
- Does rotation or revocation produce a deterministic key-set state?
- Can an omitted, reordered or replayed entry alter authorization?
- Is first-use identity binding sufficient for the handle mapping threat model?
- Are account-loss and recovery behavior explicit enough to prevent irreversible lockout?

## Transport authentication

TCP and IP-based native links have no TLS semantics. LAN prototype transfer still needs
review against the current handshake and Android implementation. Single-stream BLE and
radio links use `Noise_XX_25519_ChaChaPoly_BLAKE2s`, with device-key authentication.

Iroh/QUIC uses a separate transport identity certified by the device list. The mailbox and
relay remain application-encrypted and must not authenticate their contents merely from
the transport.

## Source-change and resume behavior

The sender pipeline encrypts and hashes chunks while streaming. It persists the first
ciphertext hash for each chunk. On resume:

- unchanged chunks may be reused;
- a changed chunk with a different ciphertext hash is never sent;
- the share fails as `SourceChanged`;
- nonce reuse is therefore limited to reproduction of identical ciphertext for a known key
  and chunk position.

Reviewers should determine whether ciphertext-hash persistence provides an adequate
workaround for source files changing between original encryption and resume.

## Threat model

### Protected

- passive and active server observation of ciphertext;
- modification of chunk ciphertext;
- replay of chunks in another share or chunk position;
- sender deletion or replacement of chunks;
- server forgery of a share header or device-chain entry;
- accidental nonce reuse across shares;
- receiving plaintext before the ChunkIndex in small and large shares.

### Not protected

- a compromised sender or recipient device;
- an attacker controlling the trusted network for unreviewed prototype LAN handshakes;
- a malicious recipient that possesses the content key;
- traffic analysis, timing, metadata or social observation;
- malware on the native OS or browser runtime;
- loss of every account device;
- a compromised platform keystore implementation.

## Known implementation assumptions

- The mailbox share size and recipient limits are enforced at the server.
- The 6-digit pairing code, if used for interactive pairing, must be over a commit-then-
  reveal key exchange and not used as a raw password or attacker-searchable proof.
- Link shares are limited to 2 GB by default when served through WebAssembly.
- The web implementation and native clients use the same `crates/crypto` code for
  verification and decryption.
- A 96-bit index is sufficient for supported share sizes and is not converted to a smaller
  integer before nonce construction.

## Required review findings

For each finding, report:

1. severity;
2. affected asset or protocol invariant;
3. attacker prerequisites;
4. exploit or verification scenario;
5. proposed fix;
6. regression test that should fail before the fix;
7. whether the finding blocks launch.

## Launch sign-off evidence

Before launch, attach or link:

- reviewer identity and organization;
- review date and version/commit;
- scope and exclusions;
- finding register;
- all fixes merged;
- regression tests;
- residual-risk acceptance.

## Code and test anchors

- `crates/crypto/src/lib.rs`: chunk encryption, nonce and Merkle root.
- `crates/proto/src/lib.rs`: ShareHeader, ChunkIndex and wire messages.
- `crates/core/src/lib.rs`: send/receive, resume and chunk verification.
- `crates/core/src/sim.rs`: replayable kill and convergence scenarios.
- `crates/store/src/lib.rs`: bitmap, ciphertext hashes and device state.
- `crates/transport/src/lib.rs`: TCP, LAN discovery and Noise transport.
- `crates/transport/src/iroh_transport.rs`: Iroh/QUIC integration.
- `crates/ffi/src/lib.rs`: native binding behavior.

## Target artifacts

The review report should be stored in `docs/security/` only after the external reviewer
provides it. Findings must be tracked as normal feature branches with tests and, when
appropriate, an ADR.
