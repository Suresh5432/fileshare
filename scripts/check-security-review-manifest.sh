#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

declare -a files=(
  docs/external-security-review.md
  crates/crypto/src/lib.rs
  crates/proto/src/lib.rs
  crates/core/src/lib.rs
  crates/core/src/sim.rs
  crates/store/src/lib.rs
  crates/transport/src/lib.rs
  crates/transport/src/iroh_transport.rs
  crates/ffi/src/lib.rs
)

printf 'Security review manifest check\n'
for file in "${files[@]}"; do
  digest="$(sha256sum "$file" | awk '{print $1}')"
  if ! rg -F "$digest" docs/security/HANDOFF.md >/dev/null; then
    echo "Missing or stale manifest digest for $file: $digest" >&2
    exit 1
  fi
  echo "$digest  $file"
done

handoff_commit="$(rg 'Handoff commit:' docs/security/HANDOFF.md | sed -E 's/.*`([0-9a-f]+)`.*/\1/')"
git cat-file -e "${handoff_commit}^{commit}" 2>/dev/null ||
  {
    echo "Handoff commit is not a valid Git commit: $handoff_commit" >&2
    exit 1
  }

echo "Handoff commit: $handoff_commit"
