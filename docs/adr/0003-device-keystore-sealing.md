# ADR-0003: Device keystore sealing

The platform keystore seals the core-generated Ed25519 and X25519 seeds. It exposes
`seal(bytes)` and `unseal(bytes)`; signing and network identity operations remain in the core.
