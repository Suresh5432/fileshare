#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

required=(
  docs/release/EVIDENCE_INDEX.md
  docs/release/EVIDENCE_SUBMISSION.md
  docs/security/HANDOFF.md
  docs/security/FINDINGS.md
  docs/security/SIGNOFF.md
)

for file in "${required[@]}"; do
  test -f "$file" || {
    echo "Missing evidence packet source: $file" >&2
    exit 1
  }
done

bash -n scripts/build-external-evidence-packet.sh
echo "External evidence packet structure passed"
