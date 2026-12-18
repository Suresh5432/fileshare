# ADR-0005: Account device chain

The first device self-signs a genesis entry. Subsequent add and revoke entries are signed by
an existing chain device. `user_id` is the BLAKE3 hash of the genesis entry.
