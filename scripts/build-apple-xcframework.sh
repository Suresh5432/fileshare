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

# Static libraries: linked into the app, so no dylib install names to fix up.
device_lib="target/aarch64-apple-ios/release/libsharely_ffi.a"
sim_lib="target/aarch64-apple-ios-sim/release/libsharely_ffi.a"
output_dir="$repo_root/apps/apple/Frameworks"
xcframework="$output_dir/SharelyFFI.xcframework"

# Clang finds a module only through a file named module.modulemap, which lets
# the generated Swift `import sharely_ffiFFI`.
headers_dir="$(mktemp -d)"
trap 'rm -rf "$headers_dir"' EXIT
cp "$repo_root/bindings/swift/sharely_ffiFFI.h" "$headers_dir/"
cp "$repo_root/bindings/swift/sharely_ffiFFI.modulemap" "$headers_dir/module.modulemap"

mkdir -p "$output_dir"
rm -rf "$xcframework"

xcodebuild -create-xcframework \
  -library "$device_lib" \
  -headers "$headers_dir" \
  -library "$sim_lib" \
  -headers "$headers_dir" \
  -output "$xcframework"

cargo run -p sharely-ffi --bin uniffi-bindgen -- generate \
  --library "target/aarch64-apple-ios/release/libsharely_ffi.dylib" \
  --language swift \
  --no-format \
  --out-dir "$repo_root/bindings/swift"

echo "Created $xcframework"
