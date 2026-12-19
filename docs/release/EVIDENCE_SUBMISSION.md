# External evidence submission

External evidence must be submitted through a pull request or protected artifact
handoff. Never commit provider credentials, purchase tokens, card details, keystore
files or private signing keys.

## Submission steps

1. Use the exact release commit and attach the reviewed or tested artifact hash.
2. Record the executor or reviewer identity and organization.
3. Place the result in the matching evidence directory:
   - `docs/security/` for cryptographic review sign-off;
   - `docs/release/device-results/` for Android or iOS physical-device runs;
   - `docs/release/provider-results/` for provider sandboxes;
   - `docs/release/signing-results/` for Android signing and closed-track runs.
4. Include timestamps, logs or screenshots with sensitive values redacted.
5. Record failures rather than inferring success.
6. Run `scripts/check-external-evidence-submission.sh`.
7. Obtain independent launch-owner approval before changing blocked evidence status.

An external executor may package repository handoff materials with:

```sh
scripts/build-external-evidence-packet.sh /protected/evidence
```

The packet excludes sensitive values only by convention: review it for secrets before
sharing it, and never include keystores or credentials.

## Required attribution

Every submitted evidence record must include:

- `Evidence submitted by`
- `Git commit`
- `Test date`
- `Artifact SHA-256` or `Report location`
- `Result`

Do not remove a failed or blocked record after a later pass; preserve the history.
