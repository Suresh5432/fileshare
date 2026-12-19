# Provider sandbox result records

Create one record per provider and release candidate:

- `storekit-<version>-<sha>.md`
- `play-<version>-<sha>.md`
- `checkout-<version>-<sha>.md`

Minimum fields:

- provider and sandbox environment;
- product IDs;
- test account;
- webhook verification method;
- purchase/renew/cancel/refund/chargeback result;
- duplicate and out-of-order replay result;
- final entitlement;
- logs and timestamps;
- known gaps.

Do not include credentials, tokens, card details or signed webhook payload secrets.

## Required pass evidence

A provider pass record must include:

- exact provider and sandbox environment;
- release candidate and Git commit;
- product/price IDs;
- sandbox test account or identifier class without credentials;
- signed webhook verification method;
- timestamped purchase/restore/renew/cancel/refund/chargeback outcomes;
- duplicate and out-of-order webhook replay outcomes;
- reconciliation evidence for the final entitlement;
- logs or screenshots with sensitive values redacted;
- known gaps and launch-blocking residual risk.

Use `Pass`, `Fail`, `Not run`, or `Blocked` explicitly for every matrix row. Never
record a pass without an execution artifact or reproducible provider event fixture.
