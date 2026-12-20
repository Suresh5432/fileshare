# Production operations runbook

## Service endpoints

- Liveness: `GET /healthz`
- Readiness: `GET /readyz`
- Billing: `/billing/*`
- Accounts and login: `/v1/accounts/*`, `/v1/auth/*`
- Mailbox: `/v1/mailbox/*` (signed chunk URLs under `/v1/mailbox/blobs/*` need no token)
- Push registration: `/v1/push/registration`
- Presence/signaling: `/v1/presence/*`, `/v1/signals/*`
- Metrics: `/metrics`

`/healthz` must not require PostgreSQL. `/readyz` must fail until PostgreSQL is reachable.

## Configuration

| Variable | Purpose |
|---|---|
| `SHARELY_ENV` | `production` refuses to start without a valid `SHARELY_URL_SIGNING_KEY` and `SHARELY_METRICS_TOKEN`, or with `SHARELY_PAYMENTS_SANDBOX=1` or `SHARELY_RATE_LIMITS=off`, and warns without `SHARELY_TRUST_PROXY=1`. Unset or `development` only warns. A malformed signing key or metrics token stops the server in any environment. |
| `DATABASE_URL` | PostgreSQL connection |
| `LISTEN_ADDR` | Bind address, default `127.0.0.1:8080` |
| `SHARELY_URL_SIGNING_KEY` | 64 hex characters. Signs mailbox chunk URLs; every instance behind one address must share it. Without it each process picks a random key and URLs stop working on restart. |
| `SHARELY_METRICS_TOKEN` | At least 32 characters. `/metrics` then requires `Authorization: Bearer <token>`; without it `/metrics` is public. |
| `SHARELY_CHECKOUT_WEBHOOK_SECRET` | At least 32 bytes. Without it checkout webhooks are refused. |
| `SHARELY_PAYMENTS_SANDBOX` | `1` accepts unverified purchases and store webhooks. Development only. |
| `SHARELY_RATE_LIMITS` | `off` turns off per-client rate limits; `shared` keeps them in Postgres so every instance on one database enforces one limit (set it whenever more than one instance runs). They are on by default, per process: sign-in and account creation allow a burst of 20 then one request every 2 s; other routes 600 then 50 a second. Refused requests get `429` with `Retry-After`. In shared mode an instance takes 30 general tokens at a time, so each instance may admit up to 30 requests beyond the limit per client; sign-in is exact. If the database is slow (over 250 ms) or unreachable, instances limit per process for 5 s and log `shared rate limits unavailable`. |
| `SHARELY_FCM_SERVICE_ACCOUNT_FILE` | Path to a Google service-account JSON key with the Firebase Cloud Messaging API enabled. Turns on push delivery to Android. |
| `SHARELY_APNS_KEY_FILE` | Path to the APNs token-signing key (`.p8`). Turns on push delivery to iOS and macOS, with `SHARELY_APNS_KEY_ID`, `SHARELY_APNS_TEAM_ID` and `SHARELY_APNS_TOPIC` (the app's bundle id). `SHARELY_APNS_SANDBOX=1` targets development builds. |
| `SHARELY_S3_BUCKET` | Keep chunk ciphertext (mailbox, links, kept files) in this S3-compatible bucket instead of Postgres, with `SHARELY_S3_ENDPOINT` (for example `https://s3.eu-central-1.amazonaws.com`), `SHARELY_S3_REGION` (default `us-east-1`), `SHARELY_S3_ACCESS_KEY_ID` and `SHARELY_S3_SECRET_ACCESS_KEY`. `SHARELY_S3_VIRTUAL_HOSTED=1` addresses the bucket as `bucket.host`. The key needs only `GetObject`, `PutObject` and `DeleteObject` on the bucket. Chunks already in Postgres stay readable there; once any chunk is in the bucket, keep the bucket configured or those chunks return `503`. |
| `SHARELY_TRUST_PROXY` | `1` takes the client address from the last `X-Forwarded-For` entry. Set it only when the server is reachable through your proxy alone, or clients can choose their own address. Without it every client behind the proxy shares one limit. |

## Production configuration

`deploy/` runs the server behind Caddy, which terminates TLS:

```sh
cp deploy/production.env.example deploy/production.env   # git ignores it
scripts/generate-production-secrets.sh                    # paste into production.env
docker compose --env-file deploy/production.env -f deploy/compose.production.yml up -d --build
```

- Caddy obtains and renews the certificate for `SHARELY_DOMAIN` (DNS must point at
  the host, ports 80 and 443 open), redirects HTTP to HTTPS, sends
  `Strict-Transport-Security`, and sets `X-Forwarded-For` to the client's address
  alone. Its `caddy-data` volume holds the certificates; keep it.
- Only Caddy publishes ports, so the server is reachable through it alone; the
  compose file sets `SHARELY_TRUST_PROXY=1` and `SHARELY_ENV=production`.
- PostgreSQL and object storage are managed services; use `sslmode=require` in
  `DATABASE_URL`.
- Keep `SHARELY_URL_SIGNING_KEY` for the life of the deployment and share it between
  instances. Rotating it only breaks chunk URLs already handed out, which expire
  within 15 minutes; the metrics token and checkout secret can rotate freely.
- Prometheus scrapes `/metrics` with `Authorization: Bearer $SHARELY_METRICS_TOKEN`.

Another TLS proxy or load balancer works the same way if it replaces
`X-Forwarded-For` rather than appending a client-supplied one, and the server is not
reachable around it.

## Deployment

1. Verify the release commit and artifact hashes.
2. Confirm migrations are backward compatible or in a maintenance window.
3. Deploy the server before routing traffic.
4. Check `/readyz`.
5. Check PostgreSQL connection and migration status.
6. Route a small percentage or limited test traffic.
7. Increase traffic only when error, latency and database metrics remain normal.
8. Roll back the deployment if readiness or error budgets fail.

Run the read-only production smoke test after deployment:

```sh
SHARELY_METRICS_TOKEN=... scripts/check-production-smoke.sh https://sharely.example
```

The smoke test requires `/healthz`, `/readyz` and `/metrics` (with the token, and
`401` without it). For an `https` URL it also requires HSTS and an HTTP-to-HTTPS
redirect.

## Database migrations

The server applies migrations at startup. Before deployment:

- back up PostgreSQL;
- verify migration order;
- verify no migration locks long-running traffic;
- confirm rollback or forward-fix procedure;
- test migration against production-sized fixture data.

Do not use destructive SQL as an automatic migration.

## Health and restart

Docker restarts the server unless explicitly stopped. Container health is liveness, not
application readiness. Load balancers should prefer `/readyz` for traffic eligibility.

Investigate repeated restarts for:

- database authentication or network failure;
- migration failure;
- listen address conflict;
- application panic;
- memory exhaustion;
- invalid environment configuration.

## Logs

Use structured environment-driven tracing. Do not log:

- provider webhook payloads;
- purchase tokens;
- card or billing secrets;
- share content keys;
- plaintext file content;
- database credentials.

Search by provider and event ID only when needed for provider reconciliation.

With push delivery configured, every pass that sends, retries or abandons
something logs a `push delivery pass` line with the counts. A notification is
retried with backoff for up to 8 attempts; an unregistered token removes its
device's registration. Pushes carry no content, only the kind of item waiting.
Without either provider the server logs `push delivery is not configured` at
start, and devices find new items by polling.

## Backup and recovery

- enable PostgreSQL point-in-time recovery;
- test restore at least per release train;
- store encrypted backup credentials outside application repositories;
- mailbox ciphertext is deleted when the last recipient reports the download, when
  the owner deletes the share, or by the five-minute retention job once the share
  expires (ADR 0010);
- verify billing provider events are retained for replay;
- with object storage, back up the bucket alongside Postgres (bucket versioning or
  replication) and restore both to the same point: a chunk row whose object is
  missing answers `503`, and an object without a row is never served. Objects are
  deleted 30 seconds or more after their row, through the `blob_deletions` queue
  (`chunk object deletion pass` in the logs); keys that keep failing stay queued
  with `last_error` and back off to hourly retries.

## Account deletion requests

People who still have the app delete their account in it (Account → Delete account),
signed by their device, with no operator involved. People who no longer have the app
use the page at `https://<server>/account/delete`, the deletion URL given to Google
Play. A request there deletes nothing: it records a contact address and whatever the
person could tell us, and logs `an account deletion request was received` with its
reference (`DR-XXXX-XXXX-XXXX`).

Handle open requests at least weekly (Google Play expects deletion within a
reasonable time; aim for under 30 days):

```sh
sharely-server deletion-requests
```

1. Verify that the person owns the account before deleting anything. Suitable
   evidence: the user id or a device fingerprint from the Account tab together with a
   store receipt, or a reply from the same address the store purchase was made with.
   An email address alone is not enough; the server does not store one per account.
2. Delete the account and close the request in one step (the same deletion as in the
   app, in one transaction):

   ```sh
   sharely-server delete-account <user_id> <reference>
   ```

   If the account no longer exists the request is closed with `no account`.
3. If ownership cannot be verified, close the request without deleting:

   ```sh
   sharely-server close-deletion-request <reference> could not be verified
   ```

4. Answer the person at their contact address, quoting the reference. Remind them that
   a store subscription must be cancelled in the store.

The commands need `DATABASE_URL`, and run the migrations first like the server does.
Closed requests, with their contact addresses, are deleted 30 days after closing by the
retention worker. The form is rate-limited like sign-in, and refuses new requests while
10,000 are open.

## Incident response

1. declare incident severity;
2. stop deploy or traffic increase;
3. preserve metrics, logs and migration state;
4. isolate database/provider dependency failures;
5. restore health before implementing a code fix;
6. publish a concise user-facing status if applicable;
7. complete a post-incident review;
8. add a replayable regression test for a repeated transfer or billing fault.
