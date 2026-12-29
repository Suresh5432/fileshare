#!/usr/bin/env bash
# Test the Linux key store against a throwaway GNOME Keyring on a D-Bus of its own, so
# the user's keyring is left alone. Needs dbus and gnome-keyring.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
HOME_BEFORE="$HOME"
place="$(mktemp -d)"
trap 'rm -rf "${place:?}"' EXIT
export CARGO_HOME="${CARGO_HOME:-$HOME_BEFORE/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME_BEFORE/.rustup}"
cargo test -p keystore --no-run
HOME="$place" XDG_DATA_HOME="$place/data" XDG_RUNTIME_DIR="$place" XDG_CONFIG_HOME="$place/config" \
  dbus-run-session -- bash -c '
    set -euo pipefail
    printf "throwaway\n" | gnome-keyring-daemon --unlock --components=secrets >/dev/null
    cargo test -p keystore --lib -- --ignored keyring'
