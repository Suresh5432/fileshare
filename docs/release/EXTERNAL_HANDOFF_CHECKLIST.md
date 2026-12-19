# External execution handoff checklist

This checklist assigns the remaining launch work that cannot be completed without
external hardware, accounts, credentials or independent reviewers.

## 1. Cryptographic review

- [ ] Assign an independent reviewer and organization.
- [ ] Send `docs/external-security-review.md` and `docs/security/HANDOFF.md`.
- [ ] Record the exact reviewed commit and review date.
- [ ] Add findings to `docs/security/FINDINGS.md`.
- [ ] Merge launch-blocking fixes through one feature branch each.
- [ ] Run re-review and complete `docs/security/SIGNOFF.md`.

## 2. Real-device validation

- [ ] Execute the Android API 26 and API 35 matrix.
- [ ] Perform a 1 GB LAN transfer on physical devices.
- [ ] Kill and restart the receiver and verify resume.
- [ ] Record sender and receiver SHA-256 hashes.
- [ ] Test multicast-blocked, route-disconnection and recovery cases.
- [ ] Reproduce each failure in `crates/core/src/sim.rs`.
- [ ] Submit records under `docs/release/device-results/`.

## 3. iOS scope and release

- [ ] Decide public launch scope: iOS and Android, or Android-only.
- [ ] On macOS, configure signing and provisioning.
- [ ] Build and archive the iOS app with the XCFramework.
- [ ] Test the signed archive on physical iPhone/iPad hardware.
- [ ] Record the archive hash and device evidence under `docs/release/device-results/`.

## 4. Provider sandboxes

- [ ] Configure StoreKit sandbox and test products.
- [ ] Configure Play Billing license testers and test products.
- [ ] Configure hosted checkout sandbox and portal.
- [ ] Test purchase, restore, renew, cancel, refund and chargeback.
- [ ] Replay duplicate and out-of-order webhook events.
- [ ] Submit redacted evidence under `docs/release/provider-results/`.

## 5. Android release signing

- [ ] Configure protected upload and Play App Signing credentials.
- [ ] Build an APK/AAB from the reviewed release commit.
- [ ] Record APK/AAB SHA-256 and certificate identity.
- [ ] Run `apksigner verify --verbose`.
- [ ] Verify package name and version code.
- [ ] Upload to a closed/internal track and test upgrade behavior.
- [ ] Submit evidence under `docs/release/signing-results/`.

## 6. Final approval

- [ ] Run `scripts/report-external-evidence.sh`.
- [ ] Run `scripts/check-external-evidence-submission.sh`.
- [ ] Run `scripts/check-external-launch-blockers.sh`.
- [ ] Update `docs/release/EVIDENCE_INDEX.md` only with verified evidence.
- [ ] Update `docs/release/LAUNCH_AUDIT.md` with the final launch decision.

The final blocker command must succeed before public launch approval. It intentionally
fails until all external evidence classes have real submitted records.
