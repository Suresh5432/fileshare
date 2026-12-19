#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

output="${1:-}"
if [[ -z "$output" ]]; then
  echo "usage: $0 <output-directory>" >&2
  exit 2
fi

mkdir -p "$output"
packet="$output/sharely-external-evidence-$(git rev-parse --short=12 HEAD)-$(date -u +%Y%m%dT%H%M%SZ)"
mkdir -p "$packet"

cp docs/external-security-review.md "$packet/"
cp docs/security/HANDOFF.md docs/security/FINDINGS.md docs/security/SIGNOFF.md "$packet/"
cp docs/release/EVIDENCE_INDEX.md docs/release/EVIDENCE_SUBMISSION.md docs/release/EXTERNAL_EXECUTION.md "$packet/"
cp docs/release/DEVICE_MATRIX.md docs/release/ANDROID_SIGNING.md "$packet/"

mkdir -p "$packet/device-results" "$packet/provider-results" "$packet/signing-results"
find docs/release/device-results -maxdepth 1 -type f -name '*.md' ! -name 'README.md' \
  -exec cp {} "$packet/device-results/" \;
find docs/release/provider-results -maxdepth 1 -type f -name '*.md' ! -name 'README.md' \
  -exec cp {} "$packet/provider-results/" \;
find docs/release/signing-results -maxdepth 1 -type f -name '*.md' ! -name 'README.md' \
  -exec cp {} "$packet/signing-results/" \;

if rg -i '(private[_ -]?key|keystore|password|purchase token|card.?number|cvv|client.?secret|webhook.?secret)' \
  "$packet/device-results" "$packet/provider-results" "$packet/signing-results" "$packet/SIGNOFF.md" >/dev/null; then
  echo "Refusing evidence packet: possible credential or secret material detected" >&2
  rm -rf "$packet"
  exit 1
fi

git rev-parse HEAD > "$packet/release-commit.txt"
find "$packet" -type f -print0 | sort -z | xargs -0 sha256sum > "$packet/SHA256SUMS"

echo "$packet"
