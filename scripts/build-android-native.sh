#!/usr/bin/env sh
set -eu

if ! command -v cargo-ndk >/dev/null 2>&1; then
    echo "cargo-ndk is required; install it with: cargo install cargo-ndk" >&2
    exit 1
fi

cargo ndk \
    -t armeabi-v7a \
    -t arm64-v8a \
    -t x86_64 \
    --platform 26 \
    -o apps/android/app/src/main/jniLibs \
    build --release -p sharely-ffi

for abi in armeabi-v7a arm64-v8a x86_64; do
    library="apps/android/app/src/main/jniLibs/$abi/libsharely_ffi.so"
    if [ ! -s "$library" ]; then
        echo "Android native library missing for $abi: $library" >&2
        exit 1
    fi
done
