#!/usr/bin/env sh
set -eu

DATABASE_URL="${DATABASE_URL:-}"
DUMP="${1:-}"
if [ -z "$DATABASE_URL" ] || [ -z "$DUMP" ]; then
  echo "usage: DATABASE_URL=... $0 <sharely.dump>" >&2
  exit 2
fi
if [ ! -f "$DUMP" ]; then
  echo "dump not found: $DUMP" >&2
  exit 2
fi
if [ "${SHARELY_CONFIRM_RESTORE:-}" != "1" ]; then
  echo "Set SHARELY_CONFIRM_RESTORE=1 to explicitly replace the target database." >&2
  exit 2
fi
if ! command -v pg_restore >/dev/null 2>&1; then
  echo "pg_restore is required" >&2
  exit 2
fi

echo "This replaces database objects from $DUMP" >&2
pg_restore --clean --if-exists --no-owner --no-acl --dbname="$DATABASE_URL" "$DUMP"
