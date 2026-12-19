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
