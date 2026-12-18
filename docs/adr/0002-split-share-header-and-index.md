# ADR-0002: Split ShareHeader and ChunkIndex

The signed ShareHeader is sent before file hashing completes. The signed ChunkIndex contains
ordered chunk hashes and a BLAKE3 root and is sent when the pipeline finishes.

Small text and clipboard shares may carry both parts in the first offer.
