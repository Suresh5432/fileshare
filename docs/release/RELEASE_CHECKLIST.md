# Release checklist

## Build identity

- [ ] Set the production application ID and version name.
- [ ] Increment `versionCode`.
- [ ] Configure a production server and TLS endpoint.
- [ ] Remove placeholder checkout URLs and provider tokens.
- [ ] Verify signing keys and certificates are separate for debug and release.
- [ ] Verify the Android release manifest disables cleartext traffic.
- [ ] Verify backup is disabled and received files remain app-private.
- [ ] Verify R8/ProGuard keeps all UniFFI and JNI classes required at runtime.

## Security review

- [ ] External cryptographic review assigned.
- [ ] Review findings fixed and retested.
- [ ] Residual launch risks accepted by the release owner.
- [ ] Device keystore and account-chain implementation verified.
- [ ] LAN prototype limitations disclosed in store text and privacy materials.

## Automated gates

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] 1 GiB benchmark in release mode above 50 MiB/s
- [ ] Android `assembleDebug`
- [ ] Android `assembleRelease`
- [ ] binding drift checks for Kotlin and Swift
- [ ] WebAssembly crypto target check

## Functional validation

- [ ] 1 GB LAN transfer on two physical Android devices.
- [ ] Kill and resume while the receiver restarts.
- [ ] Route and network disconnection recovery.
- [ ] Store sandbox purchase and restore.
- [ ] Checkout sandbox purchase and portal.
- [ ] Duplicate, renew, cancel, refund and chargeback webhook replay.
- [ ] Provider reconciliation passes against the recorded fixtures.
- [ ] Real-device failures added to `core::sim` before closure.

## Store submission

- [ ] Listing text and screenshots reviewed.
- [ ] Privacy policy published and linked.
- [ ] Data Safety declarations match implementation.
- [ ] App signing/Play App Signing configured.
- [ ] Release AAB uploaded to a closed/internal track.
- [ ] In-app purchase products created and approved.
- [ ] Support contact and incident process published.

## Final blocker gate

- [ ] `scripts/check-external-launch-blockers.sh` returns success.
