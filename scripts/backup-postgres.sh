#!/usr/bin/env sh
set -eu

DATABASE_URL="${DATABASE_URL:-}"
OUT_DIR="${OUT_DIR:-backups}"
if [ -z "$DATABASE_URL" ]; then
  echo "DATABASE_URL is required" >&2
  exit 2
fi
if ! command -v pg_dump >/dev/null 2>&1; then
  echo "pg_dump is required" >&2
  exit 2
fi

mkdir -p "$OUT_DIR"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
OUTPUT="$OUT_DIR/sharely-$STAMP.dump"
pg_dump --format=custom --no-owner --no-acl --dbname="$DATABASE_URL" --file="$OUTPUT"
sha256sum "$OUTPUT" | awk '{print $1}' > "$OUTPUT.sha256"
echo "$OUTPUT"
