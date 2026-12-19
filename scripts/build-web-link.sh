#!/usr/bin/env bash
# Build the share-link page into apps/web-link/dist, which the server serves at /l/
# when SHARELY_WEB_LINK_DIR points there (the server's default when it exists).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$repo_root/apps/web-link/dist"

cargo build --manifest-path "$repo_root/Cargo.toml" -p sharely-link-wasm \
  --release --target wasm32-unknown-unknown

rm -rf "$out"
mkdir -p "$out"
cp "$repo_root"/apps/web-link/public/* "$out/"
cp "$repo_root/target/wasm32-unknown-unknown/release/sharely_link_wasm.wasm" \
  "$out/sharely_link.wasm"
echo "built $out"
