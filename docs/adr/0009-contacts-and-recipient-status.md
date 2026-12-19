# ADR-0009: Contacts and per-recipient status

## Contacts

A contact is either a single device or an account.

- **Device contact.** Added from the 64-byte public key another device shows
  (`sharely id`, `device_info`), or saved after a first-use transfer. Its id is the
  device id, so re-adding the same device updates it, and a changed key is refused
  rather than silently replacing the pinned one.
- **Account contact.** Added from the account's device chain (ADR 0005). Its devices
  are the chain's active devices. Updates are accepted only with a chain that
  extends the cached one (`verify_extension`), so nobody can add a device to
  someone's account or undo a revocation by handing this device an older chain.

Each contact records how it was verified: `first_use` (keys accepted unchecked),
`fingerprint` (the user compared codes on both screens) or `qr` (scanned).
Verification only goes up. A device belongs to at most one contact.

Transfers with a contact use `TrustPolicy::Known` with its active devices, so a
revoked or unknown device is refused before any offer or data. Receiving "from
contacts" accepts any active device of any contact.

## Per-recipient status

The outbox has one row per `(share, recipient device)`, driven by the pure
`transition_outbox` function in one SQLite transaction per event:

- `connecting` once the recipient has identified itself and passed the trust check
  (an untrusted peer gets no row);
- `sending` after it accepts the offer;
- `awaiting_receipt` after the signed index is sent;
- `done` on a valid signed `Downloaded` receipt, which is stored with the row;
- `failed` with reason `declined: …` when the recipient declines;
- back to `queued`, with the error as the reason, on any other failure, so the
  share can be retried.

Older databases gain the outbox's `updated_at` and `receipt_blob` columns on open
(`PRAGMA user_version` 1).
