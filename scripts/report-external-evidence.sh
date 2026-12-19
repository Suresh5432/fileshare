#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

print_status() {
  local label="$1"
  local pattern="$2"
  local directory="$3"
  local count
  count="$(find "$directory" -maxdepth 1 -type f -name "$pattern" ! -name 'README.md' 2>/dev/null | wc -l)"
  if (( count > 0)); then
    echo "$label: Evidence files present ($count)"
  else
    echo "$label: Blocked"
  fi
}

if rg -n '^- *Name: *[^[:space:].]|^- *Organization: *[^[:space:].]|^- *Review date: *[^[:space:].]|^- *Reviewed Git commit: *[^[:space:].]' docs/security/SIGNOFF.md >/dev/null; then
  echo "Cryptographic review: Evidence fields present"
else
  echo "Cryptographic review: Blocked"
fi

print_status "Android real-device" '*.md' docs/release/device-results
print_status "iOS signed-device" '*-ios-*.md' docs/release/device-results
print_status "Provider sandbox" '*.md' docs/release/provider-results
print_status "Android release signing" '*.md' docs/release/signing-results
