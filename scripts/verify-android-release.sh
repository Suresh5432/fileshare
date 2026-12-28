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

echo "APK SHA-256: $(sha256sum "$APK" | awk '{print $1}')"

if command -v aapt2 >/dev/null 2>&1; then
  aapt2 dump badging "$APK" |
    grep -E '^(package:|sdkVersion:|targetSdkVersion:)'
elif command -v aapt >/dev/null 2>&1; then
  aapt dump badging "$APK" |
    grep -E '^(package:|sdkVersion:|targetSdkVersion:)'
else
  echo "aapt/aapt2 is required for package identity verification" >&2
  exit 2
fi
