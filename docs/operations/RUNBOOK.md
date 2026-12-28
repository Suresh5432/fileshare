# Production operations runbook

## Service endpoints

- Liveness: `GET /healthz`
- Readiness: `GET /readyz`
- Billing: `/billing/*`; provider webhooks at `/webhooks/stripe`, `/webhooks/play`,
  `/webhooks/storekit` (see Payments below)
- Accounts and login: `/v1/accounts/*`, `/v1/auth/*`
- Crash reports: `POST /v1/crash-reports` (device bearer token required)
- Mailbox: `/v1/mailbox/*` (signed chunk URLs under `/v1/mailbox/blobs/*` need no token)
- Push registration: `/v1/push/registration`
- Presence/signaling: `/v1/presence/*`, `/v1/signals/*`
- Metrics: `/metrics`

`/healthz` must not require PostgreSQL. `/readyz` must fail until PostgreSQL is reachable.

## Configuration

| Variable | Purpose |
|---|---|
| `SHARELY_ENV` | `production` refuses to start without a valid `SHARELY_URL_SIGNING_KEY` and `SHARELY_METRICS_TOKEN`, or with `SHARELY_APPSTORE_ALLOW_SANDBOX=1`, a Stripe test-mode key or `SHARELY_RATE_LIMITS=off`, and warns without `SHARELY_TRUST_PROXY=1`. Unset or `development` only warns. A malformed signing key or metrics token stops the server in any environment. |
| `DATABASE_URL` | PostgreSQL connection |
| `LISTEN_ADDR` | Bind address, default `127.0.0.1:8080` |
| `SHARELY_URL_SIGNING_KEY` | 64 hex characters. Signs mailbox chunk URLs; every instance behind one address must share it. Without it each process picks a random key and URLs stop working on restart. |
| `SHARELY_METRICS_TOKEN` | At least 32 characters. `/metrics` then requires `Authorization: Bearer <token>`; without it `/metrics` is public. |
| `SHARELY_STRIPE_*` | Card checkout for web and desktop. All of `SHARELY_STRIPE_SECRET_KEY` (a secret `sk_` or restricted `rk_` key), `SHARELY_STRIPE_WEBHOOK_SECRET` (`whsec_...`, from the webhook endpoint), `SHARELY_STRIPE_PRICE_ID` (the paid plan's recurring price), `SHARELY_STRIPE_SUCCESS_URL` and `SHARELY_STRIPE_CANCEL_URL` (`https://` pages to return to), and optionally `SHARELY_STRIPE_PORTAL_RETURN_URL`. Without them checkout is refused. |
| `SHARELY_PLAY_*` | Google Play subscriptions. All of `SHARELY_PLAY_PACKAGE_NAME`, `SHARELY_PLAY_SERVICE_ACCOUNT_FILE` (a service-account key with access to the app in Play Console), `SHARELY_PLAY_PUBSUB_AUDIENCE` (the audience set on the Pub/Sub push subscription) and `SHARELY_PLAY_PUBSUB_SERVICE_ACCOUNT` (the account the push subscription authenticates as); optionally `SHARELY_PLAY_PRODUCT_IDS` (default `paid.monthly`). |
| `SHARELY_APPSTORE_*` | App Store subscriptions. `SHARELY_APPSTORE_BUNDLE_ID` and `SHARELY_APPSTORE_ROOT_CERT_FILE` (Apple Root CA - G3, `AppleRootCA-G3.cer` from apple.com/certificateauthority). Optional: `SHARELY_APPSTORE_PRODUCT_IDS` (default `paid.monthly`), `SHARELY_APPSTORE_APP_APPLE_ID`, an In-App Purchase key (`SHARELY_APPSTORE_KEY_FILE`, `SHARELY_APPSTORE_KEY_ID`, `SHARELY_APPSTORE_ISSUER_ID`) so the server can ask the App Store Server API for a subscription's state, and `SHARELY_APPSTORE_ALLOW_SANDBOX=1` (sandbox and TestFlight purchases unlock the plan; never in production). |
| `SHARELY_RATE_LIMITS` | `off` turns off per-client rate limits; `shared` keeps them in Postgres so every instance on one database enforces one limit (set it whenever more than one instance runs). They are on by default, per process: sign-in and account creation allow a burst of 20 then one request every 2 s; other routes 600 then 50 a second. Refused requests get `429` with `Retry-After`. In shared mode an instance takes 30 general tokens at a time, so each instance may admit up to 30 requests beyond the limit per client; sign-in is exact. If the database is slow (over 250 ms) or unreachable, instances limit per process for 5 s and log `shared rate limits unavailable`. |
| `SHARELY_FCM_SERVICE_ACCOUNT_FILE` | Path to a Google service-account JSON key with the Firebase Cloud Messaging API enabled. Turns on push delivery to Android. Build the Android app for the same Firebase project: set `SHARELY_FCM_PROJECT_ID`, `SHARELY_FCM_APP_ID`, `SHARELY_FCM_API_KEY` and `SHARELY_FCM_SENDER_ID` (in its Android app settings; not secret) as repository variables, for the test build and the signed-release workflow. |
| `SHARELY_APNS_KEY_FILE` | Path to the APNs token-signing key (`.p8`). Turns on push delivery to iOS and macOS, with `SHARELY_APNS_KEY_ID`, `SHARELY_APNS_TEAM_ID` and `SHARELY_APNS_TOPIC` (the app's bundle id). `SHARELY_APNS_SANDBOX=1` targets development builds. |
| `SHARELY_S3_BUCKET` | Keep chunk ciphertext (mailbox, links, kept files) in this S3-compatible bucket instead of Postgres, with `SHARELY_S3_ENDPOINT` (for example `https://s3.eu-central-1.amazonaws.com`), `SHARELY_S3_REGION` (default `us-east-1`), `SHARELY_S3_ACCESS_KEY_ID` and `SHARELY_S3_SECRET_ACCESS_KEY`. `SHARELY_S3_VIRTUAL_HOSTED=1` addresses the bucket as `bucket.host`. The key needs only `GetObject`, `PutObject` and `DeleteObject` on the bucket. Chunks already in Postgres stay readable there; once any chunk is in the bucket, keep the bucket configured or those chunks return `503`. |
| `SHARELY_SMTP_URL` | The mail service that sends sign-in codes, with its account: `smtps://user:password@host` or `smtp://user:password@host:587?tls=required`. Write `@` in the user name as `%40`. Without it addresses are not confirmed and a forgotten web password cannot be reset. Needs the next two. |
| `SHARELY_MAIL_FROM` | The sender of those emails, such as `Sharely <codes@example.com>`. The service must be allowed to send for the domain (SPF, DKIM). |
| `SHARELY_MAIL_DOMAIN_CHECK` | `off` sends codes without asking the name servers first whether the address's domain takes email. For tests. |
| `SHARELY_RECOVERY_KEY` | 64 hex characters. Opens the accounts whose email address was confirmed (ADR 0013), so keep it secret, for the life of the deployment, and apart from the database backups. |
| `SHARELY_GOOGLE_CLIENT_ID`, `SHARELY_GOOGLE_CLIENT_SECRET` | Together they offer "Connect Google Contacts" under Add a friend: a Web application client from Google Cloud with the People API on, the scope `contacts.readonly`, and `https://<your address>/l/dashboard` as an authorized redirect URI. Until Google has verified the app, only test users you list can use it. |
| `SHARELY_GUEST_LINKS` | `off` requires an account to share a file by link or on the Nearby page. On by default, with limits on size, time and space (ADR 0013). |
| `SHARELY_STUN_URLS` | Comma-separated `stun:` addresses that help browsers on different networks connect directly on the Nearby page (ADR 0014). Whoever runs them sees visitors' addresses. Empty by default; files between networks then go by an encrypted link. |
| `SHARELY_SUPPORT_EMAIL` | The address people write to. Publishes the home page at `/`, the privacy policy at `/privacy` and the support page at `/support`, all naming this address; without it they answer `404`. `SHARELY_BACKUP_RETENTION_DAYS` (default 7) is the backup retention period the policy states, so keep it equal to how long backups really live. |
| `SHARELY_BACKUP_S3_BUCKET` | Only with `deploy/compose.single-host.yml`: the bucket its `backup` service copies each dump to, using the `SHARELY_S3_ENDPOINT`, `SHARELY_S3_REGION` and key settings above. The key then also needs `PutObject` and `DeleteObject` on this bucket. Use a different bucket from `SHARELY_S3_BUCKET`. |
| `SHARELY_TRUST_PROXY` | `1` takes the client address from the last `X-Forwarded-For` entry. Set it only when the server is reachable through your proxy alone, or clients can choose their own address. Without it every client behind the proxy shares one limit, and the Nearby page cannot find others on the same network. |

## Setting up email codes

Any SMTP service works. These steps are for [Resend](https://resend.com), whose free plan
sends 100 emails a day and 3,000 a month (checked December 2026).

1. In Resend, add the domain. It asks for DNS records on the names `send`, `rsend`,
   `resend._domainkey` and `_dmarc`. Add them where the domain's DNS is managed, and leave the records
   of the domain itself alone: they serve incoming mail. Do not turn on receiving.
2. When the domain is verified, make an API key with sending access only, for that domain.
3. In `deploy/production.env`, set `SHARELY_SMTP_URL=smtps://resend:API-KEY@smtp.resend.com`,
   `SHARELY_MAIL_FROM=Sharely <codes@example.com>` with the domain, and
   `SHARELY_RECOVERY_KEY` to the output of `openssl rand -hex 32`. Keep a copy of the
   recovery key in a password manager: it must never change.
4. `scripts/check-mail.sh you@example.com` sends a test email with these settings.
5. Start the server again. `/v1/auth/options` then answers `{"email_codes":true}`.

Over the service's limit, codes do not arrive and the server logs `a sign-in code could not
be sent`. Nobody can then confirm an address or reset a password until the limit renews.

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
  within 15 minutes; the metrics token can rotate freely. Payment secrets rotate as
  described under Payments.
- Prometheus scrapes `/metrics` with `Authorization: Bearer $SHARELY_METRICS_TOKEN`.

### Everything on one machine

`deploy/compose.single-host.yml` adds PostgreSQL and a daily backup to the same
machine, for a small deployment without a managed database:

```sh
cp deploy/production.env.example deploy/production.env
scripts/generate-production-secrets.sh    # paste into production.env, with POSTGRES_PASSWORD
docker compose --env-file deploy/production.env \
  -f deploy/compose.production.yml -f deploy/compose.single-host.yml up -d --build
scripts/check-production-smoke.sh https://<domain>
```

- Set `SHARELY_DOMAIN` and delete the `DATABASE_URL` and `SHARELY_S3_*` lines unless
  there is a bucket: the compose file sets `DATABASE_URL` itself, and without a bucket
  chunk ciphertext is kept in PostgreSQL, so the disk is the limit for stored files.
- The database is in the `postgres-data` volume and is reachable only from the other
  containers. `docker compose down -v` deletes it.
- The `backup` service writes a dump to `deploy/backups` when it starts and then once a
  day, and removes dumps older than `SHARELY_BACKUP_KEEP_DAYS` (default 7). They are on
  the same disk as the database, so a lost disk loses both: set
  `SHARELY_BACKUP_S3_BUCKET` and each dump is also copied to that bucket and removed
  from it at the same age (`backup was not copied to the bucket` in the service's log
  means a copy failed). A deleted account stays in these dumps until they are removed.
- A newly made key can be refused for several minutes: Oracle Object Storage answered
  `403 SignatureDoesNotMatch` on and off for about five minutes after its customer
  secret key was generated. Wait before deciding the key is wrong.
- The machine needs ports 80 and 443 open to the internet, about 2 GB of memory to
  build the image, and Docker with the compose plugin. To update: `git pull`, then the
  same `up -d --build`.
- Restore as in `BACKUP_RESTORE.md`, with the server stopped
  (`docker compose ... stop server`) and the scripts run in the `backup` container,
  where `DATABASE_URL` is set and the dumps are under `/backups`.

Another TLS proxy or load balancer works the same way if it replaces
`X-Forwarded-For` rather than appending a client-supplied one, and the server is not
reachable around it.

## Crash reports

Android crash reporting is opt-in and off by default in Settings. With the switch
on, a crash leaves a bounded pending report in app-private storage, which is sent
on a later launch only when the device still has the switch on, an account and a
server. `POST /v1/crash-reports` requires the device's bearer token, accepts at
most 16 KiB of JSON with `app`, `version`, `message`, `stack` and `occurred_at`
(RFC3339 or Unix seconds), and refuses empty or oversized text. Reports are stored
in `crash_reports` with the account and device IDs and a server `received_at`;
report contents are never logged.

The retention worker deletes reports 30 days after receipt (not after the
client-supplied time) and logs the count in `retention cleanup completed` as
`crash_reports`. Account deletion cascades to this table from `accounts` and
`devices`, so reports go with the account. For support, query by account without
printing report text:

```sql
SELECT id, encode(user_id, 'hex'), received_at, occurred_at
FROM crash_reports WHERE user_id = decode($1, 'hex') ORDER BY received_at DESC;
```

## Payments

Paid plans are off until a provider is configured: a server without any
`SHARELY_STRIPE_*`, `SHARELY_PLAY_*` or `SHARELY_APPSTORE_*` setting sells nothing,
refuses every purchase and webhook, and the apps offer no purchase. Each provider
can be turned on alone; a partly configured provider stops the server at start-up.
The configured product ids are added to `billing_products` (mapped to the `paid`
plan) at start-up.

### Stripe (web and desktop)

1. Create a Product with a recurring Price; set `SHARELY_STRIPE_PRICE_ID`.
2. Add a webhook endpoint `https://<domain>/webhooks/stripe` for
   `checkout.session.completed`, `checkout.session.async_payment_succeeded`,
   `customer.subscription.created`, `.updated`, `.deleted`, `.paused`, `.resumed`,
   `invoice.paid`, `invoice.payment_failed`, `charge.refunded` and
   `charge.dispute.created`; set `SHARELY_STRIPE_WEBHOOK_SECRET`.
3. Turn on the Customer Portal (cancel and update payment method).
4. Set the pages Stripe sends people back to. The web dashboard is built for this:
   `SHARELY_STRIPE_SUCCESS_URL=https://<domain>/l/dashboard?billing=done`,
   `SHARELY_STRIPE_CANCEL_URL=https://<domain>/l/dashboard?billing=cancelled` and
   `SHARELY_STRIPE_PORTAL_RETURN_URL=https://<domain>/l/dashboard`. Set the last one
   too: it defaults to the success page, which says a payment was made.
5. A restricted key needs write access to Checkout Sessions, Customer Portal and
   Subscriptions, and read access to Charges.

The server fetches each subscription from Stripe rather than trusting the event body,
so replays and out-of-order events are harmless. A full refund or a dispute revokes
the account's Stripe subscriptions and cancels them at Stripe. Deleting an account
through the app cancels its Stripe subscriptions first; the operator command
`delete-account` does not, so cancel them in the Stripe dashboard before running it.

### Google Play (Android)

1. In Play Console create the subscription (`paid.monthly` by default) with a base
   plan.
2. Create a service account, invite it in Play Console with "View financial data"
   and "Manage orders and subscriptions", and give its key to
   `SHARELY_PLAY_SERVICE_ACCOUNT_FILE`.
3. Create a Pub/Sub topic, grant `google-play-developer-notifications@system.gserviceaccount.com`
   publish rights, and set it as the app's Real-time developer notifications topic.
4. Add a push subscription to `https://<domain>/webhooks/play` with authentication
   on: pick a service account (`SHARELY_PLAY_PUBSUB_SERVICE_ACCOUNT`) and an audience
   (`SHARELY_PLAY_PUBSUB_AUDIENCE`, normally the endpoint URL).

The server checks every purchase with the Play Developer API, refuses one whose
obfuscated account id is not the submitting account's, and acknowledges it (Play
refunds purchases left unacknowledged for three days). Licence testers' purchases
are test purchases in Play.

### App Store (iOS and macOS)

1. In App Store Connect create the auto-renewable subscription (`paid.monthly` by
   default).
2. Set the App Store Server Notifications V2 URL to `https://<domain>/webhooks/storekit`
   for production (and sandbox on a staging server).
3. Download Apple Root CA - G3 and point `SHARELY_APPSTORE_ROOT_CERT_FILE` at it.
4. Optionally create an In-App Purchase key for the App Store Server API.

Every transaction, renewal info and notification is a JWS checked against the
configured root, Apple's marker extensions and the signing key. A transaction must
carry the submitting account's `appAccountToken`.

### Running it

- Events are stored in `billing_provider_events` before they are processed. A
  provider is asked to redeliver only when the failure may pass (provider API or
  database unavailable); other failures are kept in `last_error` and acknowledged.
- Every 10 minutes the server retries unprocessed events (up to 10 attempts) and asks
  the provider again about live subscriptions: every 12 hours, and every 15 minutes
  in the hour before a period ends. Without an App Store API key, App Store
  subscriptions end at their stored expiry unless a notification extends them.
- Events still failing after 10 attempts:

  ```sql
  SELECT provider, event_id, attempts, last_error, received_at
  FROM billing_provider_events
  WHERE processed_at IS NULL ORDER BY received_at;
  ```

  Fix the cause, then `UPDATE billing_provider_events SET attempts = 0 WHERE ...`
  to have them retried.
- Secret rotation: Stripe signs with every active endpoint secret while one is
  rolled, so roll it in Stripe, update `SHARELY_STRIPE_WEBHOOK_SECRET` and restart
  before the old one expires. Rotate the Stripe API key, the Play service-account
  key and the App Store key by creating the new one, deploying it, and then revoking
  the old one.
- An operator can grant a plan by hand with a `billing_entitlements` row whose
  `source_subscription` is NULL; subscriptions do not overwrite it while it lasts.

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

## App downloads

The website's home page offers the apps that `deploy/downloads/apps.json` names. Caddy
serves that folder at `/download/`; an app missing from the list shows "Coming soon".

1. Run `android-signed-release` with a version (`x.y.z`) and the version code
   x * 1000000 + y * 1000 + z, and `desktop-release` with the same version. Both take
   their signing keys from the repository's secrets. Keep a copy of the keys elsewhere:
   without them, installed apps cannot be updated.
2. Download both artifacts, try the apps, and put them in the folder:

   ```sh
   scripts/publish-downloads.sh deploy/downloads android 0.2.0 app-release.apk
   scripts/publish-downloads.sh deploy/downloads desktop 0.2.0 sharely-desktop-0.2.0/
   ```

The Mac and Windows apps look at `/download/latest.json` for a new version
(`SHARELY_UPDATE_URL`). The Android app reads `apps.json` when it opens and says when
a newer version is there; people then download it again and install it over the old one.
Neither desktop app is signed with Apple or Microsoft, so both systems warn at first.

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
   An email address alone is not enough: the server has one only for some accounts, and
   never confirmed that it is theirs.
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
