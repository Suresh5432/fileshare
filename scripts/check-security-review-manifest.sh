#!/usr/bin/env bash
set -euo pipefail

# Verifies that docs/security/HANDOFF.md describes the code at its handoff commit.
# Hashes are taken from that commit, not the working tree, so development can
# continue while the reviewer works on the frozen commit. Moving the review to new
# code means updating both the handoff commit and the manifest in HANDOFF.md.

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

handoff_commit="$(rg 'Handoff commit:' docs/security/HANDOFF.md | sed -E 's/.*`([0-9a-f]+)`.*/\1/')"
git cat-file -e "${handoff_commit}^{commit}" 2>/dev/null ||
  {
    echo "Handoff commit is not a valid Git commit: $handoff_commit" >&2
    echo "(CI checkouts need full history: actions/checkout with fetch-depth: 0)" >&2
    exit 1
  }

printf 'Security review manifest check at handoff commit %s\n' "$handoff_commit"
changed=0
for file in "${files[@]}"; do
  digest="$(git show "${handoff_commit}:${file}" | sha256sum | awk '{print $1}')" ||
    {
      echo "File missing at handoff commit: $file" >&2
      exit 1
    }
  if ! rg -F "\`$file\` | \`$digest\`" docs/security/HANDOFF.md >/dev/null; then
    echo "Missing or stale manifest digest for $file at $handoff_commit: $digest" >&2
    exit 1
  fi
  echo "$digest  $file"
  if ! git diff --quiet "$handoff_commit" -- "$file" 2>/dev/null; then
    changed=$((changed + 1))
  fi
done

echo "Handoff commit: $handoff_commit"
if [[ "$changed" -gt 0 ]]; then
  echo "Note: $changed review-scoped file(s) changed since the handoff commit;" \
    "a release candidate needs a re-review or an updated handoff."
fi
