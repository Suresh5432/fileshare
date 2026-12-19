# Security review handoff

This directory holds external cryptographic review evidence.

## Handoff order

1. Send `docs/external-security-review.md` and `HANDOFF.md` to the reviewer.
2. Confirm the reviewed commit and SHA-256 file manifest.
3. Record findings in `FINDINGS.md`.
4. Use one feature branch per launch-blocking fix.
5. Merge fixes and add regression tests.
6. Record residual-risk acceptance in `SIGNOFF.md`.

Use `INTAKE.md` to establish reviewer identity, scope and deliverables before review
starts. Build a reproducible handoff archive with:

```sh
scripts/build-external-review-package.sh /protected/review
```

The archive always contains the reviewed code as it is at the handoff commit named in
`HANDOFF.md`, whatever is checked out. `scripts/check-security-review-manifest.sh`
(run in CI) checks the manifest against that commit, so development can continue
during the review; it prints a note when review-scoped files have changed since.
Before release, either have the changes re-reviewed or move the handoff commit and
manifest forward and send the reviewer the difference.

## Artifact rules

- Do not fabricate reviewer status or conclusions.
- Do not mark findings resolved until code and tests are merged.
- Preserve finding IDs when a finding is corrected or re-tested.
- Redact secrets and personally sensitive user data.
- Attach only the data needed for independent review.
