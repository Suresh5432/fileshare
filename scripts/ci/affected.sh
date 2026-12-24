#!/usr/bin/env bash
# Says which of the costly macOS jobs a change can affect. Reads the changed paths on
# stdin, one per line, and prints `web=` and `desktop=` lines for $GITHUB_OUTPUT.
# When a new directory feeds the web page or the desktop app, add it here.
set -euo pipefail

web=false
desktop=false
while IFS= read -r path; do
  case "$path" in
    Cargo.toml | Cargo.lock | scripts/ci/affected.sh) web=true desktop=true ;;
  esac
  # The download page and the crates compiled into its WebAssembly.
  case "$path" in
    apps/web-link/* | crates/link-wasm/* | crates/crypto/* | crates/envelope/* | crates/proto/* | \
      scripts/build-web-link.sh | .github/workflows/web-link.yml) web=true ;;
  esac
  # The desktop app: every crate but the command-line tool and the web page's own.
  case "$path" in
    crates/cli/* | crates/link-wasm/*) ;;
    apps/desktop/* | crates/* | .github/workflows/desktop.yml) desktop=true ;;
  esac
done
echo "web=$web"
echo "desktop=$desktop"
