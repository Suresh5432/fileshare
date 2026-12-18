# ADR-0007: Protocol and runtime decisions

- P2P transport: start with `iroh`; fall back to `quinn` only if documented spike gates fail.
- Runtime: one Tokio multi-thread runtime owned by core.
- SQLite: bundled rusqlite with WAL and one writer thread.
- Wire encoding: postcard for binary frames and JSON for HTTP DTOs.
- Transport identity: separate QUIC key certified by the device chain.
