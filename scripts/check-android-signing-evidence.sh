#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

results_dir="docs/release/signing-results"
mapfile -t records < <(find "$results_dir" -maxdepth 1 -type f -name '*.md' ! -name 'README.md' | sort)

if (( ${#records[@]} == 0 )); then
  echo "Release signing evidence: blocked (no result records)"
  exit 0
fi

required_fields=(
  "Git commit"
  "Rust library commit"
  "APK SHA-256"
  "Package name"
  "Version name"
  "Version code"
  "Upload certificate SHA-256"
  "Play App Signing upload certificate"
  "apksigner"
  "Closed/internal track"
  "Upgrade test"
  "Artifact"
)

failed=0
for record in "${records[@]}"; do
  for field in "${required_fields[@]}"; do
    if ! rg -F "$field:" "$record" >/dev/null; then
      echo "$record: missing required field: $field" >&2
      failed=1
    fi
  done

  if rg -i '\bPass(ed)?\b' "$record" >/dev/null &&
     rg -i '(keystore|private key|password|secret)' "$record" >/dev/null; then
    echo "$record: possible signing secret in evidence record" >&2
    failed=1
  fi
done

if (( failed != 0)); then
  exit 1
fi

echo "Android signing evidence records pass structural validation"
