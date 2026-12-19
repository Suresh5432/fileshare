#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

failed=0

check_records() {
  local directory="$1"
  local label="$2"
  local count=0

  while IFS= read -r -d '' record; do
    count=$((count + 1))
    for field in "Evidence submitted by" "Git commit" "Test date" "Result"; do
      if ! rg -F "$field:" "$record" >/dev/null; then
        echo "$record: missing required field: $field" >&2
        failed=1
      fi
    done
    if rg -i '(private[_ -]?key|keystore|password|store password|purchase token|card.?number|cvv|client.?secret|webhook.?secret)' "$record" >/dev/null; then
      echo "$record: possible credential or secret material" >&2
      failed=1
    fi
  done < <(find "$directory" -maxdepth 1 -type f -name '*.md' ! -name 'README.md' -print0)

  echo "$label evidence records: $count"
}

check_records docs/release/device-results "Device"
check_records docs/release/provider-results "Provider"
check_records docs/release/signing-results "Signing"

if rg -n '^- *Name: *$|^- *Organization: *$|^- *Review date: *$|^- *Reviewed Git commit: *$|^- *Report location: *$' docs/security/SIGNOFF.md >/dev/null; then
  echo "docs/security/SIGNOFF.md: external reviewer sign-off fields are incomplete" >&2
  failed=1
fi

if (( failed != 0)); then
  exit 1
fi

echo "External evidence submission structure passed"
