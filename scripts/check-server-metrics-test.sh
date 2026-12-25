#!/usr/bin/env bash
# Cases for scripts/check-server-metrics.py; run by CI's repository-checks job.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
work="$(mktemp -d)"

sample() { # sample <file> <2xx> <5xx> <readiness failures>
  printf 'sharely_http_requests_total %s\nsharely_http_responses_total{class="2xx"} %s\nsharely_http_responses_total{class="5xx"} %s\nsharely_readiness_failures_total %s\n' \
    "$(($2 + $3))" "$2" "$3" "$4" > "$work/$1"
}
expect() { # expect <exit status> <previous> <current> <what>
  status=0
  ./check-server-metrics.py "$work/$2" "$work/$3" >/dev/null 2>&1 || status=$?
  if [ "$status" != "$1" ]; then
    echo "check-server-metrics: $4: exit $status, expected $1" >&2
    exit 1
  fi
}

sample base 1000 0 0
sample quiet 1500 0 0
sample one-error 1050 1 0
sample errors 1200 5 0
sample few-among-many 2000 5 0
sample unready 1100 0 2
sample restarted 10 0 0
printf 'unrelated_metric 1\n' > "$work/empty"

expect 0 missing base "a first sample"
expect 0 base quiet "no errors"
expect 0 base one-error "one stray 5xx"
expect 1 base errors "5 of 205 responses 5xx"
expect 0 base few-among-many "5 of 1005 responses 5xx"
expect 1 base unready "readiness failures"
expect 0 errors restarted "counters reset by a restart"
expect 1 base empty "a sample without the counters"
echo "check-server-metrics: ok"
