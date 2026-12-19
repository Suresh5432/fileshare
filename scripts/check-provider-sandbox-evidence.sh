#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

results_dir="docs/release/provider-results"
mapfile -t records < <(find "$results_dir" -maxdepth 1 -type f -name '*.md' ! -name 'README.md' | sort)

if (( ${#records[@]} == 0 )); then
  echo "Provider sandbox evidence: blocked (no result records)"
  exit 0
fi

required_fields=(
  "Provider"
  "Sandbox environment"
  "Git commit"
  "Product"
  "Webhook verification"
  "Purchase"
  "Restore"
  "Renew"
  "Cancel"
  "Refund"
  "Chargeback"
  "Duplicate replay"
  "Out-of-order replay"
  "Final entitlement"
  "Logs"
)

failed=0
for record in "${records[@]}"; do
  for field in "${required_fields[@]}"; do
    if ! rg -F "$field:" "$record" >/dev/null; then
      echo "$record: missing required field: $field" >&2
      failed=1
    fi
  done

  if rg -i '\b(Pass|Passed)\b' "$record" >/dev/null; then
    if rg -i 'token|secret|card.?number|cvv|password' "$record" >/dev/null; then
      echo "$record: possible credential or payment secret in provider evidence" >&2
      failed=1
    fi
  fi
done

if (( failed != 0)); then
  exit 1
fi

echo "Provider sandbox evidence records pass structural validation"
