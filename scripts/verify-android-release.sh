#!/usr/bin/env sh
set -eu

APK="${1:-}"
if [ -z "$APK" ]; then
  echo "usage: $0 <release.apk>" >&2
  exit 2
fi
if [ ! -f "$APK" ]; then
  echo "APK not found: $APK" >&2
  exit 2
fi
if ! command -v apksigner >/dev/null 2>&1; then
  echo "apksigner is required" >&2
  exit 2
fi

apksigner verify --verbose "$APK"
apksigner verify --print-certs "$APK"
