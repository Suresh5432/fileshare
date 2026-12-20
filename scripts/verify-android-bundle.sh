#!/usr/bin/env sh
set -eu

BUNDLE="${1:-}"
if [ -z "$BUNDLE" ]; then
  echo "usage: $0 <release.aab>" >&2
  exit 2
fi
if [ ! -f "$BUNDLE" ]; then
  echo "AAB not found: $BUNDLE" >&2
  exit 2
fi
for tool in jarsigner keytool unzip sha256sum; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "$tool is required" >&2
    exit 2
  fi
done

unzip -t "$BUNDLE"
jarsigner -verify "$BUNDLE"
keytool -printcert -jarfile "$BUNDLE"
echo "AAB SHA-256: $(sha256sum "$BUNDLE" | awk '{print $1}')"
