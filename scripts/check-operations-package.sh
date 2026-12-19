#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

required_files=(
  docs/operations/RUNBOOK.md
  docs/operations/ALERTS.md
  docs/operations/BACKUP_RESTORE.md
  scripts/backup-postgres.sh
  scripts/restore-postgres.sh
  scripts/check-production-smoke.sh
)

for file in "${required_files[@]}"; do
  if [[ ! -f "$file" ]]; then
    echo "Missing operations package file: $file" >&2
    exit 1
  fi
done

rg -F '/healthz' docs/operations/RUNBOOK.md >/dev/null
rg -F '/readyz' docs/operations/RUNBOOK.md >/dev/null
rg -F '/metrics' docs/operations/RUNBOOK.md >/dev/null
rg -F 'SHARELY_CONFIRM_RESTORE=1' docs/operations/BACKUP_RESTORE.md >/dev/null
bash -n scripts/backup-postgres.sh scripts/restore-postgres.sh scripts/check-production-smoke.sh

echo "Post-launch operations package structure passed"
