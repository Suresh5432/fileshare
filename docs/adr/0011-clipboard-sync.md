# ADR-0011: Clipboard sync

Status: accepted. Covers WP-16 (spec: sync documents, clipboard row). CRDT documents
(WP-17) are in ADR 0012.

## Decision

- **A clipboard item is a one-chunk share.** `ShareKind::Clipboard` (appended to the
  enum, so existing encodings are unchanged) with the ordinary `ShareHeader`: a fresh
  content key, wrapped with HPKE to each recipient device and bound to the item id,
  ChaCha20-Poly1305 over one chunk, Ed25519 signature by the sending device. The payload
  `(mime, data)` is inside the chunk; the header's `manifest` is empty, so the server
  learns neither type nor size beyond the ciphertext length. No new cryptography.
- **Own devices only.** The core keeps this device's own account chain
  (`set_own_chain` in `crates/core/src/account.rs`: first chain must list this device, later ones must extend it). A
  sender addresses the chain's other active devices; a receiver accepts only senders
  active in that chain. The server also refuses an item unless the calling device
  signed it and every recipient is another active device of the same account.
- **Last writer by server sequence.** The server numbers items (`BIGSERIAL`), keeps only
  the newest per account, and deletes it after 10 minutes. Devices store the newest
  sequence applied and ignore anything not newer, so replays and stale items do
  nothing.
- **Delivery.** `GET /v1/clipboard?after=&wait=` long-polls up to 25 s and is woken by
  an in-process notify when an item is posted; mobile devices also get a content-free
  push (`push_notifications`, kind `clipboard`). Measured in the integration test: a
  waiting device receives the item well under the 2 s target.
- **Off by default.** Sync runs only after the user turns it on (`set_clipboard_sync`).
- **Limits.** 1 MB of content; the item's own expiry may be at most 10 minutes after its
  creation and is checked with 24 h of clock leeway; the server's TTL uses its clock.

## Failure handling

A bad item (undecryptable, malformed, expired) is skipped: its sequence is recorded so
it is not fetched again. An item from a sender missing from the cached chain is not
recorded and surfaces as `StaleAccountChain`, so the app refreshes the chain and offers
the item again; a device added since the last refresh is the usual cause.

## Not covered

- Clipboard capture and paste are per-platform app code (WP-16's `apps` part).
- With several server instances, a long poll on one instance is not woken by a post on
  another; it sees the item on its next poll or via push. A shared notify (Postgres
  `LISTEN/NOTIFY`) is the follow-up when there is more than one instance.
- The CLI has no server client yet, so clipboard sync is exercised through the FFI,
  core tests, and the server integration tests.
