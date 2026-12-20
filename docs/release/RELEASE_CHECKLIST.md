# Release checklist

## Build identity

- [ ] Set the production application ID and version name.
- [ ] Increment `versionCode` through `SHARELY_ANDROID_VERSION_CODE`.
- [ ] Configure a production server and TLS endpoint.
- [x] Remove placeholder checkout URLs and provider tokens.
- [ ] Verify signing keys and certificates are separate for debug and release.
- [ ] Verify the Android release manifest disables cleartext traffic.
- [ ] Verify backup is disabled and received files remain app-private.
- [ ] Verify R8/ProGuard keeps all UniFFI and JNI classes required at runtime.

## First release: free tier

- [ ] Decide whether the first release sells the paid plan. To launch free, leave every
      `SHARELY_STRIPE_*`, `SHARELY_PLAY_*` and `SHARELY_APPSTORE_*` setting unset; the
      apps then offer no purchase.
- [x] Payment and checkout methods are removed from the FFI and generated Kotlin
      and Swift bindings for the first release.
- [x] Define free-tier server usage allowances: 2 GB per mailbox share, 5 GB mailbox
      quota, 7-day share expiry, 10 recipients per share, and 3 active share links
      with a 2 GB link size cap. LAN transfers that do not use the server remain free
      and unlimited; no connection-count cap is defined for LAN peers.
- [x] Enforce and verify those allowances on the server, including quota accounting,
      expiry, link and recipient caps, and clear limit errors. Connection allowances
      must apply to server-backed connections only; define a numeric cap before release
      if the product intends to cap concurrent devices or sessions. Verified in
      `crates/server/tests/free_tier.rs`; no device or session cap is defined yet
      (REMAINING_WORK 1.5).
- [x] Show users their usage and connection limits and explain when they are reached.
      Account → Show usage on Android and iOS; plan-limit refusals explain themselves.
      No numeric connection cap is defined, so none is shown.
- [ ] Store listing and help materials describe the free-tier limits accurately.

## Payments

- [x] Payment entry points stay off unless a provider is configured on the server.
- [x] Remove local paid-entitlement grants; only accept entitlements verified and
      issued by the server.
- [x] Replace placeholder checkout and management URLs with configured provider
      sessions.
- [x] Verify provider purchases and process lifecycle events idempotently, including
      renewal, cancellation, refund and chargeback (`crates/server/tests/payments.rs`).
- [x] Reconciliation, webhook security and secret rotation documented (`RUNBOOK.md`,
      "Payments").
- [ ] Before selling: configure each provider, run its sandbox end to end, and buy,
      renew, cancel and refund on a real device.
- [ ] Store listings and the privacy policy describe the subscription, its price and
      how to cancel.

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
- [ ] Android `bundleRelease`
- [ ] binding drift checks for Kotlin and Swift
- [ ] WebAssembly crypto target check

## Functional validation

- [ ] 1 GB LAN transfer on two physical Android devices.
- [ ] Kill and resume while the receiver restarts.
- [ ] Route and network disconnection recovery.
- [ ] Real-device failures added to `core::sim` before closure.

## Store submission

- [ ] Listing text and screenshots reviewed.
- [ ] Privacy policy published and linked.
- [ ] Data Safety declarations match implementation.
- [ ] App signing/Play App Signing configured.
- [ ] Release AAB uploaded to a closed/internal track.
- [ ] Support contact and incident process published.

## Final blocker gate

- [ ] `scripts/check-external-launch-blockers.sh` returns success.
