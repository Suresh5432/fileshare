# ADR-0004: Ciphertext deduplication scope

Chunk hashes cover ciphertext. Cross-share deduplication is disabled because share-specific
keys make identical source chunks differ. Server keys are `shares/{share_id}/{chunk_hash}`.
