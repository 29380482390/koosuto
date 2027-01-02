#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

# Generate metadata from the unstripped host library. Keep the CLI out of the APK.
cargo build --locked -p koosuto-uniffi --lib
cargo run --locked -p koosuto-uniffi --bin uniffi-bindgen -- generate \
    --library "${CARGO_TARGET_DIR:-target}/debug/libkoosuto_uniffi.so" \
    --language kotlin --no-format --out-dir android/app/src/main/java
cargo ndk --platform 26 -t arm64-v8a -t x86_64 -o android/app/src/main/jniLibs \
    build --locked --release --no-default-features --lib -p koosuto-uniffi
