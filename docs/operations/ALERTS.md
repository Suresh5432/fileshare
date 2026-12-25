# Alerting baseline

Alerts are launch prerequisites. Values are placeholders and should be tuned from observed
traffic after private beta.

## Pages immediately

| Signal | Trigger | First action |
|---|---|---|
| Server liveness | `/healthz` unavailable for 2 minutes | Check container/process state |
| Readiness | `/readyz` unavailable for 2 minutes | Check PostgreSQL and migrations |
| Readiness failures | `sharely_readiness_failures_total` increases | Check database pool and connectivity |
| HTTP 5xx | `sharely_http_responses_total{class="5xx"}` above 1% | Inspect logs and recent deployment |
| Database connections | Acquisition failures or pool saturation | Inspect connection count and slow queries |
| HTTP 5xx | Above 1% for 5 minutes | Inspect server logs and recent deployment |
| Provider webhook | Verification or processing failures | Check provider status and event uniqueness |
| Billing reconciliation | Entitlement mismatch or retry backlog | Inspect provider events and subscriptions |

`.github/workflows/uptime.yml` covers the first four rows from outside. Every 15
minutes it requests `/healthz`, `/readyz` and the public pages of the server named by
the repository variable `SHARELY_DEFAULT_SERVER`, and checks that the certificate has
more than 14 days left. With the repository secret `SHARELY_METRICS_TOKEN` (the
server's metrics token) it also reads `/metrics` and compares it with the run before
(`scripts/check-server-metrics.py`): it fails if readiness failures went up, or if more
than 1% of responses, and at least 3, were 5xx. A failed run is the alert; GitHub
emails the repository's owner about it. Scheduled runs can start several minutes late,
and GitHub turns a schedule off after 60 days without repository activity. The
database, webhook and billing rows have no metrics yet.

## Reviews daily

- disk usage and PostgreSQL growth;
- mailbox share expiration and orphan cleanup;
- failed migrations;
- repeat device and relay errors;
- webhook duplicates and delayed events;
- backup success and restore freshness.

## Reviews weekly

- error-budget trend;
- latency percentiles;
- database bloat and long transactions;
- container restart count;
- provider reconciliation drift;
- dependency and base-image updates.

## Incident labels

Use labels for `database`, `relay`, `mailbox`, `billing`, `transport`, `auth`, `deployment`
and `security`. Security incidents should follow the external-review and secret-rotation
procedure rather than normal provider debugging.
