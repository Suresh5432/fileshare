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
commit="$(git rev-parse HEAD)"
stamp="$(date -u +%Y%m%dT%H%M%SZ)"
packet="$output/sharely-crypto-review-${commit:0:12}-${stamp}"
mkdir -p "$packet"

files=(
  docs/external-security-review.md
  docs/security/HANDOFF.md
  docs/security/INTAKE.md
  docs/security/FINDINGS.md
  docs/security/SIGNOFF.md
  crates/crypto/src/lib.rs
  crates/proto/src/lib.rs
  crates/core/src/lib.rs
  crates/core/src/sim.rs
  crates/store/src/lib.rs
  crates/transport/src/lib.rs
  crates/transport/src/iroh_transport.rs
  crates/ffi/src/lib.rs
)

for file in "${files[@]}"; do
  mkdir -p "$packet/$(dirname "$file")"
  cp "$file" "$packet/$file"
done

printf 'Repository: Suresh5432/fileshare\nCommit: %s\nGenerated: %s\n' \
  "$commit" "$stamp" > "$packet/REVIEW_TARGET.txt"

(
  cd "$packet"
  find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 sha256sum
) > "$packet/SHA256SUMS"
tar -C "$output" -czf "${packet}.tar.gz" "$(basename "$packet")"

echo "${packet}.tar.gz"
