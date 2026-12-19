#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Apple XCFramework builds require macOS." >&2
  exit 1
fi

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

targets=(
  aarch64-apple-ios
  aarch64-apple-ios-sim
)

for target in "${targets[@]}"; do
  rustup target add "$target"
  cargo build --release -p sharely-ffi --target "$target"
done

device_lib="target/aarch64-apple-ios/release/libsharely_ffi.dylib"
sim_lib="target/aarch64-apple-ios-sim/release/libsharely_ffi.dylib"
headers_dir="$repo_root/bindings/swift"
output_dir="$repo_root/apps/apple/Frameworks"
xcframework="$output_dir/SharelyFFI.xcframework"

mkdir -p "$output_dir"
rm -rf "$xcframework"

xcodebuild -create-xcframework \
  -library "$device_lib" \
  -headers "$headers_dir" \
  -library "$sim_lib" \
  -headers "$headers_dir" \
  -output "$xcframework"

cargo run -p sharely-ffi --bin uniffi-bindgen -- generate \
  --library "$device_lib" \
  --language swift \
  --no-format \
  --out-dir "$repo_root/bindings/swift"

echo "Created $xcframework"
