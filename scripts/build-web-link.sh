#!/usr/bin/env bash
# Build the web pages into apps/web-link/dist, which the server serves when
# SHARELY_WEB_LINK_DIR points there (the server's default when it exists).
# Needs Rust with the wasm32-unknown-unknown target, and Node 22 or newer.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
web="$repo_root/apps/web-link"

cargo build --manifest-path "$repo_root/Cargo.toml" -p sharely-link-wasm \
  --release --target wasm32-unknown-unknown

# Vite copies `public` as it is.
mkdir -p "$web/public"
cp "$repo_root/target/wasm32-unknown-unknown/release/sharely_link_wasm.wasm" \
  "$web/public/sharely_link.wasm"

npm --prefix "$web" ci --no-audit --no-fund
npm --prefix "$web" run build
echo "built $web/dist"
