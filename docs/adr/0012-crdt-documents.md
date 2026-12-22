# ADR-0012: Synced documents (CRDT)

Status: accepted. Covers WP-17 (spec: sync documents, notes and folders rows).

## Decision

- **Library.** `automerge` 0.13 (spec default), wrapped by `crates/sync`, which knows
  nothing about keys or transport. It pulls in `hexane` 1.0.0-alpha.6, a pre-release
  dependency of automerge; all new dependencies are MIT, Apache-2.0 or Zlib licensed.
- **Two document kinds.** A *note* has a title and a text body (positions count Unicode
  scalar values on every platform). A *folder* has a title and a map from relative
  path to file entry: size, BLAKE3 content hash, the share carrying the body, and a
  modified time. File bodies move as ordinary shares (spec). Deletion is an edit, so
  it reaches devices that are offline.
- **Ops are one-chunk shares.** Each edit's change batch is encrypted under a fresh
  key, wrapped to every active device of the account (the sender included, so a device
  that loses its copy can rebuild it), in a header of kind `SyncOp { doc }` signed by
  the sending device. Same envelope as files and clipboard items: no new cryptography.
  The header binds the document id, so the server cannot move ops between documents.
- **Own devices only.** Sealing uses this device's verified account chain; receivers
  accept ops only from active devices in it. The server also refuses ops not signed by
  the calling device, not for the named document, or addressed beyond the caller's
  account.
- **Server log.** `sync_ops` holds ops per account and document in `BIGSERIAL` order.
  `GET /v1/sync/changes?after=&wait=` long-polls for documents with newer ops (a push
  of kind `sync_doc` also goes to the other devices); `GET .../ops?after=` pages
  through a document's ops.
- **Local state.** `sync_docs(doc_id, crdt_state, last_op_seq)` as in the spec, plus a
  `sync_outbox` of sealed ops the app posts and then marks posted.

## Snapshots, compaction and new devices

A snapshot is the whole document as one op, posted with `?snapshot_through=N`; the
server deletes the document's ops up to `N` in the same transaction. Ops sealed before
a device joined were not wrapped to it, so when `set_own_chain` sees a new device it
queues a snapshot of every document; the new device skips the old ops and reads
everything from the snapshot. Apps also call `compact_document` about monthly.

A device that has skipped any op of a document may lack those changes, so its
snapshots never set `snapshot_through`: it can serve new devices but never deletes
history it does not hold. Devices that were present all along do the compaction.

## Measured

- Three devices editing one note concurrently, synced through the server in different
  orders, converge (core and server integration tests).
- A 1,000-file folder: import, concurrent edits on three devices, sync through
  PostgreSQL and merge in 0.74 s total (release build, one machine).

## Folders on disk

`sharely_core::directory::sync_directory` compares each path on disk and in the folder
with what both held after the last run, and applies the difference both ways.

- That record is a file in the directory itself, bound to the folder, the device and
  the directory's location. A missing directory is an error; a replaced one has no
  record, so nothing in it counts as deleted.
- An edit beats a deletion. When both sides edited, the folder's version keeps the name
  and the local one becomes `name (conflict 1a2b3c4d).ext`, after its content hash, so
  devices with the same version choose the same name. This includes an edit that was
  already sent but lost to a concurrent one: automerge keeps the loser, and
  `Document::lost_file_hashes` reports it.
- Symbolic links are neither followed nor written through, and what cannot be read or
  named on this system is skipped and reported, never treated as deleted.
- Empty directories, permissions and modification times are not synced.

## Not covered

- Watching a directory for changes is app and platform work; the core does the sync
  itself, as described below.
- One op is at most 1.5 MB of automerge data. Very large documents would need
  multi-chunk ops.
- No storage quota on synced documents yet; plan limits apply to mailbox and links only.
- Sharing a document with contacts is out of scope; documents are own-devices only.
- With several server instances the long poll wakes only on its own instance, as for
  clipboard items (ADR 0011).
