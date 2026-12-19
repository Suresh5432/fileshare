# Cryptographic review handoff

## Review target

- Repository: `Suresh5432/fileshare`
- Handoff commit: `4bbdffd032bc6b487d9cd297419b1b8fea61e406`
- Review package: `docs/external-security-review.md`
- Review type: external cryptographic protocol and implementation review

## Requested scope

Review:

- chunk nonce and associated data;
- ShareHeader/ChunkIndex split;
- Merkle root and chunk verification;
- source-change and resume behavior;
- keystore sealing and key separation;
- device-chain authorization;
- Iroh/QUIC and Noise transport identity;
- webhook and billing state are not crypto review scope unless they affect trust roots.

## Package manifest

| File | SHA-256 |
|---|---|
| `docs/external-security-review.md` | `4a6ffd29a4012e81f22c9d5889a7f2539f2149691528e32f76616974cf877af0` |
| `crates/crypto/src/lib.rs` | `c9fa613a2c00bd3fdafb7691528371a61339a30268bd72e89ef49a174b5ff3e7` |
| `crates/proto/src/lib.rs` | `061756cce5adda625f396e0120e13d91552a586ca050b5a17c7f9398bfbb1b17` |
| `crates/core/src/lib.rs` | `6d8fa39f64a54de5d411e6453b868fccad839bae0f99737d66649b282b62e82f` |
| `crates/core/src/sim.rs` | `f632fb22d654cb6aff16496032fad2433039b6be73ffd41f1306dc759da02737` |
| `crates/store/src/lib.rs` | `ea023b37ad30298997562cf7cf7716e513995b24ad1e084fb844e6e4ce9d34c8` |
| `crates/transport/src/lib.rs` | `a7d80cca605aaa22cc90c4111bc5fceb1fdbf13027283b41b377f491bae215f8` |
| `crates/transport/src/iroh_transport.rs` | `23f950b6cf81995a3b56984fc46873decc41189de1a9b436b6e7286055b837f7` |
| `crates/ffi/src/lib.rs` | `4c9f280042699e77300a85e678c725ab44354afc01ba2be68afbb7fb21f1a1bd` |

## Validation baseline

- workspace formatting passes;
- strict workspace Clippy passes;
- workspace tests pass;
- 1 GiB benchmark has passed at 807.89 MiB/s;
- replay and 1 GiB restart simulator test passes.

## Reviewer deliverables

- executive findings summary;
- severity-rated finding register;
- protocol or implementation fixes;
- launch-blocking and residual-risk classification;
- review date and reviewed commit;
- reviewer identity and organization;
- scope and exclusions.
