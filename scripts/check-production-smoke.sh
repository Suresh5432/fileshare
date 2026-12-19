#!/usr/bin/env sh
set -eu

BASE_URL="${1:-${SHARELY_BASE_URL:-}}"
if [ -z "$BASE_URL" ]; then
  echo "usage: $0 <base-url>" >&2
  exit 2
fi

if ! command -v curl >/dev/null 2>&1; then
  echo "curl is required" >&2
  exit 2
fi

BASE_URL="${BASE_URL%/}"

health="$(curl -fsS --retry 3 --retry-delay 1 --connect-timeout 3 "$BASE_URL/healthz")"
ready="$(curl -fsS --retry 3 --retry-delay 1 --connect-timeout 3 "$BASE_URL/readyz")"
metrics="$(curl -fsS --retry 3 --retry-delay 1 --connect-timeout 3 "$BASE_URL/metrics")"

printf '%s' "$health" | grep -q 'ok'
printf '%s' "$ready" | grep -q 'ready'
printf '%s' "$metrics" | grep -q 'sharely_http_requests_total'
printf '%s' "$metrics" | grep -q 'sharely_readiness_checks_total'

echo "Production smoke: health, readiness and metrics passed"
