#!/usr/bin/env sh
# Read-only checks against a deployed server:
#   scripts/check-production-smoke.sh https://sharely.example
# With SHARELY_METRICS_TOKEN set, /metrics is read with it and must refuse a
# request without it. For an https URL, HSTS and the HTTP-to-HTTPS redirect are
# checked too. SMOKE_CURL_OPTIONS passes extra curl options (for example -k
# against a local CA).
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
CURL="curl -fsS --retry 3 --retry-delay 1 --connect-timeout 3 ${SMOKE_CURL_OPTIONS:-}"

health="$($CURL "$BASE_URL/healthz")"
ready="$($CURL "$BASE_URL/readyz")"
printf '%s' "$health" | grep -q 'ok'
printf '%s' "$ready" | grep -q 'ready'

if [ -n "${SHARELY_METRICS_TOKEN:-}" ]; then
  metrics="$($CURL -H "Authorization: Bearer $SHARELY_METRICS_TOKEN" "$BASE_URL/metrics")"
  status="$(curl -sS -o /dev/null -w '%{http_code}' ${SMOKE_CURL_OPTIONS:-} "$BASE_URL/metrics")"
  if [ "$status" != "401" ]; then
    echo "/metrics answered $status without the token; expected 401" >&2
    exit 1
  fi
else
  status="$(curl -sS -o /dev/null -w '%{http_code}' ${SMOKE_CURL_OPTIONS:-} "$BASE_URL/metrics")"
  if [ "$status" = "401" ]; then
    echo "/metrics needs the token: set SHARELY_METRICS_TOKEN" >&2
    exit 1
  fi
  metrics="$($CURL "$BASE_URL/metrics")"
fi
printf '%s' "$metrics" | grep -q 'sharely_http_requests_total'
printf '%s' "$metrics" | grep -q 'sharely_readiness_checks_total'

case "$BASE_URL" in
  https://*)
    headers="$($CURL -D - -o /dev/null "$BASE_URL/healthz")"
    if ! printf '%s' "$headers" | grep -qi '^strict-transport-security:'; then
      echo "no Strict-Transport-Security header" >&2
      exit 1
    fi
    host="${BASE_URL#https://}"
    case "$host" in
      *:*) echo "custom port: HTTP redirect not checked" ;;
      *)
        redirect="$(curl -sS -o /dev/null -w '%{http_code} %{redirect_url}' ${SMOKE_CURL_OPTIONS:-} "http://$host/healthz")"
        case "$redirect" in
          30[1278]\ https://*) ;;
          *)
            echo "HTTP is not redirected to HTTPS: $redirect" >&2
            exit 1
            ;;
        esac
        ;;
    esac
    echo "Production smoke: TLS, health, readiness and metrics passed"
    ;;
  *)
    echo "Production smoke: health, readiness and metrics passed"
    ;;
esac
