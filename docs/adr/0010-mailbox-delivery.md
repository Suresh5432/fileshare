# ADR-0010: Mailbox delivery

The mailbox holds ciphertext for recipients who are offline. It stores what the
sender gives it, checks who may read it, and forgets it as soon as it can.

## Creating a share

The sender uploads its signed share header (`PUT /v1/mailbox/shares/{id}`). The
server checks that:

- the header's id is the share id in the path;
- the header's sender is the calling device, and the signature verifies with that
  device's enrolled key (same signing bytes as `sharely_core::envelope`);
- the recipient count, declared size and expiry fit the owner's plan, and the
  declared size is no more than the header's chunks can hold.

The header's recipients become the share's recipient list. The server never
receives a content key.

## Moving chunks

Chunks are uploaded by the owner and downloaded by the owner or a recipient, either
with the bearer token or through signed URLs from `POST …/chunk-urls`. A signed URL
binds method, share, chunk index and expiry with HMAC-SHA256 under
`SHARELY_URL_SIGNING_KEY`, and lasts 15 minutes. URLs need no token, so a platform's
background transfer service can use them. Replacing the Postgres chunk table with an
object store would hand out the store's own presigned URLs from the same endpoint.

Uploads stop at the size the owner declared (and was charged quota for). `complete`
requires every chunk and makes the share immutable.

Recipients cannot see a share, even its existence, until it is complete. Anyone
else gets 404.

## Notifying recipients

Completing a share queues one push notification per recipient device. It carries
only the share id: no file name, size or sender. The push worker delivers due
notifications through a `PushSender` (APNs, FCM), retries temporary failures with
backoff up to 8 attempts, and forgets tokens the provider rejects. No provider is
wired in yet, so devices find shares by polling `GET /v1/mailbox/inbox`, which
they also call when woken.

## Deleting

A recipient reports `POST …/downloaded` once it has the whole share. When the last
recipient has, the share and its chunks are deleted and the owner's quota is
released (build design 2.4). Otherwise the owner can delete it, or the retention job
removes it on expiry. Retention also clears expired presence, signals, login
challenges, tokens and old push rows.

## Clients

`sharely_core::mailbox` does the sending and receiving with no network code;
`sharely-net` makes the HTTP calls, and the UniFFI facade and the CLI join the two.

- A receiver accepts a share only from a device it already knows: an active device
  of its own account or a non-revoked contact device. The inbox still lists shares
  from other devices, without a name, so the user can add the sender as a contact.
- Chunks are authenticated by their AEAD tags; the signed header fixes the chunk
  count. The mailbox carries no `ChunkIndex`, which the server cannot check anyway,
  so there is nothing extra to verify at the end.
- Downloads resume from the chunk bitmap while the output file exists. Uploads do
  not resume: a failed send deletes its share to release quota and starts over
  with a new share id and key.
- Chunk upload routes accept bodies up to `MAX_CHUNK_BYTES`; axum's 2 MB default
  had refused any chunk larger than that.

## File names (formerly a known gap)

The signed header used to carry the file name (`manifest`) in clear, so the server
learned the names of mailbox files. The manifest is now sealed to the recipients
(`crypto::manifest`): a `FileManifest` (name and a MIME type guessed from it) is
encrypted with ChaCha20-Poly1305 under `blake3::derive_key("Sharely 2026-12 share
manifest v1", content_key)`, a key used for nothing else and once per share, so the
nonce is fixed; the share id is the associated data, and a version byte leads. Only
devices the content key is wrapped to can read it, and the header signature still
covers it. Receivers write every route's chunks to `share-<id>` as before, so a
transfer can still finish on another route, and once complete move the file to the
sender's name, made safe and never over an existing file (`place_received_file`).
A manifest that does not open leaves the file as `share-<id>`.

This changes the share header (`manifest` is now bytes) and needs crypto review
before release: the derivation context, the fixed nonce under a per-share key, and
what a sender can do with a hostile name (handled by `link::safe_file_name`).
