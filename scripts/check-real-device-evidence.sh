#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

results_dir="docs/release/device-results"
mapfile -t records < <(find "$results_dir" -maxdepth 1 -type f -name '*.md' ! -name 'README.md' | sort)

if (( ${#records[@]} == 0 )); then
  echo "Real-device evidence: blocked (no result records)"
  exit 0
fi

required_fields=(
  "Git commit"
  "Rust library commit"
  "Test date"
  "Sender model"
  "Receiver model"
  "Source SHA-256"
  "Receiver SHA-256"
  "Sender logs"
  "Receiver logs"
)

failed=0
for record in "${records[@]}"; do
  for field in "${required_fields[@]}"; do
    if ! rg -F "$field:" "$record" >/dev/null; then
      echo "$record: missing required field: $field" >&2
      failed=1
    fi
  done

  if rg -i '\|\s*Pass(ed)?\s*\|' "$record" >/dev/null; then
    source_hash="$(rg -o '[0-9a-fA-F]{64}' <(rg 'Source SHA-256:' "$record") || true)"
    receiver_hash="$(rg -o '[0-9a-fA-F]{64}' <(rg 'Receiver SHA-256:' "$record") || true)"
    if [[ -z "$source_hash" || -z "$receiver_hash" || "$source_hash" != "$receiver_hash" ]]; then
      echo "$record: passing result has missing or mismatched source/receiver SHA-256" >&2
      failed=1
    fi
  fi
done

if (( failed != 0)); then
  exit 1
fi

echo "Real-device evidence records pass structural validation"
