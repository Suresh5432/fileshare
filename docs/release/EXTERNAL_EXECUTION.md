# External launch execution package

This package separates repository preparation from external launch work. It does not claim
that an external task passed; it defines the evidence required to mark it passed.

Use `docs/release/EXTERNAL_HANDOFF_CHECKLIST.md` for the owner-by-owner execution
checklist and evidence submission sequence.

Use `docs/release/EVIDENCE_INDEX.md` as the status overview and
`scripts/report-external-evidence.sh` to refresh its evidence presence summary.

## 1. iOS release

### Repository preconditions

- Swift bindings exist under `bindings/swift/`.
- `apps/apple/README.md` documents binding generation.
- Apple keychain sealing and StoreKit integration remain explicit work.

### Execution record

Create `docs/release/device-results/<version>-ios-<sha>.md` and record:

- macOS and Xcode versions;
- deployment target;
- signing team and provisioning profile type;
- archive or IPA SHA-256;
- physical device model and iOS version;
- peer discovery and transfer result;
- keychain, background and app-lifecycle result;
- StoreKit sandbox result;

Do not mark iOS complete until a signed archive is built on macOS and tested on a device.

## 2. Real-device execution

Use `docs/release/DEVICE_MATRIX.md`. A pass record must include source and receiver hashes,
throughput, logs, network type, app and OS versions, and a release commit.

No device result should be inferred from a simulator or emulator only.

For each failure:

1. reproduce with a fixed seed;
2. add a simulator test;
3. merge the fix;
4. re-run the physical device;
5. attach the replay key and evidence.

## 3. Provider sandbox execution

Record provider setup and results in `docs/release/provider-results/<version>.md`.

Required matrices:

| Provider | Purchase | Restore | Renew | Cancel | Refund/Chargeback |
|---|---|---|---|---|---|
| StoreKit | Pending | Pending | Pending | Pending | Pending |
| Play Billing | Pending | Pending | Pending | Pending | Pending |
| Hosted checkout | Pending | Pending | Pending | Pending | Pending |

For each provider:

- use sandbox/test credentials only;
- verify webhook signatures;
- replay duplicate and out-of-order events;
- compare the final entitlement to the provider state;
- verify reconcile behavior after missed webhooks;
- verify no plaintext card data reaches Sharely logs.

Do not commit provider credentials or webhook secrets.

## 4. Release signing

Use `docs/release/ANDROID_SIGNING.md`.

Required evidence:

- keystore/certificate identity recorded by SHA-256 fingerprint;
- package name and version code verified;
- APK/AAB built from the release commit;
- `apksigner verify --verbose` pass;
- Play App Signing upload certificate verified;
- closed/internal track upgrade test pass;
- CI secrets are masked and not persisted.

## 5. External review

Use `docs/security/HANDOFF.md`, `FINDINGS.md` and `SIGNOFF.md`.

Required evidence:

- reviewer identity and organization;
- report and review date;
- exact reviewed commit;
- findings and remediation;
- re-review and residual-risk acceptance.
