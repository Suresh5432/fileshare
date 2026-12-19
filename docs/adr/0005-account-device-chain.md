# ADR-0005: Account device chain

The first device self-signs a genesis entry. Subsequent add and revoke entries are signed by
an existing chain device. `user_id` is the BLAKE3 hash of the genesis entry.

## Implementation notes (crate `crypto`, module `chain`)

- Every entry carries `seq` and the BLAKE3 hash of the previous entry, and is signed
  (context `device-chain`) by a device active at that point. The server can withhold
  the tail of a chain but cannot forge, edit or reorder entries.
- An `Add` entry includes the new device's own signature over the user id and its
  record (context `pairing`), so an existing device cannot enroll keys whose owner did
  not agree, and a proof made for one account cannot enroll the device into another.
- A device id is derived from its two public keys; records whose id does not match
  their keys are rejected.
- Revoked devices can never be re-added, and the last active device cannot be revoked.
- Clients accept a fetched chain only through `verify_extension`: it must extend the
  chain cached in `store.device_chains`, which stops a server rolling a client back
  to a chain from before a revoke.
- Pairing: a QR code carries a `PairingPayload`; without a camera, two devices run a
  commit-then-reveal exchange and compare a 6-digit code (`crypto::pairing`).
