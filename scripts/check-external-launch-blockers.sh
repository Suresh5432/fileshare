#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

blocked=()

if rg -n '^-? *\[ ?\]|^- *Name: *$|- *Organization: *$|- *Review date: *$|- *Reviewed Git commit: *$' docs/security/SIGNOFF.md >/dev/null; then
  blocked+=("external cryptographic review sign-off")
fi

if ! find docs/release/device-results -maxdepth 1 -type f -name '*.md' ! -name 'README.md' | grep -q .; then
  blocked+=("physical-device evidence")
fi

if ! find docs/release/provider-results -maxdepth 1 -type f -name '*.md' ! -name 'README.md' | grep -q .; then
  blocked+=("provider sandbox evidence")
fi

if ! find docs/release/signing-results -maxdepth 1 -type f -name '*.md' ! -name 'README.md' | grep -q .; then
  blocked+=("release signing evidence")
fi

if ! find docs/release/device-results -maxdepth 1 -type f -name '*-ios-*.md' | grep -q .; then
  blocked+=("iOS signed-device evidence")
fi

if (( ${#blocked[@]} == 0)); then
  echo "External launch blockers: none detected"
  exit 0
fi

echo "PUBLIC LAUNCH BLOCKED"
printf ' - %s\n' "${blocked[@]}" >&2
exit 1
