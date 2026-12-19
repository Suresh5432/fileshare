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
