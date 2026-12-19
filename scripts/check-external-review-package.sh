#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

required=(
  docs/external-security-review.md
  docs/security/HANDOFF.md
  docs/security/INTAKE.md
  docs/security/FINDINGS.md
  docs/security/SIGNOFF.md
)

for file in "${required[@]}"; do
  test -f "$file" || {
    echo "Missing external review package file: $file" >&2
    exit 1
  }
done

bash -n scripts/build-external-review-package.sh scripts/check-external-review-package.sh
scripts/check-security-review-manifest.sh

echo "External cryptographic review package structure passed"
