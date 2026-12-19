#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

test -f Cargo.toml
test -f Cargo.lock
test -f .github/dependabot.yml

cargo metadata --format-version 1 --no-deps >/dev/null
cargo update --dry-run >/dev/null

rg -F 'package-ecosystem: cargo' .github/dependabot.yml >/dev/null
rg -F 'package-ecosystem: github-actions' .github/dependabot.yml >/dev/null

echo "Repository maintenance package passed"
