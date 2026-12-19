# External evidence index

This index is the single handoff view for external launch evidence. It must remain
`Blocked` until the corresponding artifacts contain verified external execution records.

| Evidence area | Status | Required location | Completion rule |
|---|---|---|---|
| Cryptographic review | Blocked | `docs/security/SIGNOFF.md` | Independent report, findings, fixes and residual-risk acceptance |
| Android real-device matrix | Blocked | `docs/release/device-results/` | Minimum matrix passes with source/receiver hashes and logs |
| iOS real-device and archive | Blocked | `docs/release/device-results/*-ios-*.md` | Signed archive and physical-device evidence |
| StoreKit sandbox | Blocked | `docs/release/provider-results/` | Purchase, restore and webhook reconciliation pass |
| Play Billing sandbox | Blocked | `docs/release/provider-results/` | Purchase, restore and webhook reconciliation pass |
| Hosted checkout sandbox | Blocked | `docs/release/provider-results/` | Checkout, portal and webhook reconciliation pass |
| Android release signing | Blocked | `docs/release/signing-results/` | Certificate, APK/AAB, verification and closed-track evidence |

Do not change a status to `Pass` based only on repository automation. Attach the
exact commit, artifact hash or workflow run and the external executor or reviewer.

Submission instructions: `docs/release/EVIDENCE_SUBMISSION.md`.

Owner checklist: `docs/release/EXTERNAL_HANDOFF_CHECKLIST.md`.
