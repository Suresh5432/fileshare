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
# Package the code the reviewer is asked to review: the handoff commit named in
# HANDOFF.md, not whatever happens to be checked out.
commit="$(rg 'Handoff commit:' docs/security/HANDOFF.md | sed -E 's/.*`([0-9a-f]+)`.*/\1/')"
git cat-file -e "${commit}^{commit}"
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
  case "$file" in
    # Review instructions and records are current; reviewed material is frozen.
    docs/security/*) cp "$file" "$packet/$file" ;;
    *) git show "${commit}:${file}" > "$packet/$file" ;;
  esac
done

printf 'Repository: Suresh5432/fileshare\nCommit: %s\nPackaged from: %s\nGenerated: %s\n' \
  "$commit" "$(git rev-parse HEAD)" "$stamp" > "$packet/REVIEW_TARGET.txt"

(
  cd "$packet"
  find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 sha256sum
) > "$packet/SHA256SUMS"
tar -C "$output" -czf "${packet}.tar.gz" "$(basename "$packet")"

echo "${packet}.tar.gz"
