#!/usr/bin/env bash
# Prepares sdk/kotlin for Gradle: the Kotlin UniFFI generates and the native library for each
# Android ABI, under src/main. Needs cargo-ndk and an NDK (ANDROID_NDK_HOME). Then, in sdk/kotlin,
# `gradle assembleRelease testReleaseUnitTest` writes build/outputs/aar/sluice-android-release.aar.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
kotlin="$root/sdk/kotlin"
cd "$root"

# The host library, which the generator reads and the unit tests load.
cargo build -p sluice-uniffi --release --lib
case "$(uname -s)" in
  Darwin) host=libsluice.dylib ;;
  *) host=libsluice.so ;;
esac

rm -rf "$kotlin/src/main/kotlin" "$kotlin/src/main/jniLibs"
cargo run -p sluice-uniffi --release --features cli --bin uniffi-bindgen -- \
  generate --library "target/release/$host" --language kotlin --out-dir "$kotlin/src/main/kotlin"

# API 24 matches minSdk in build.gradle.kts. cargo-ndk writes each ABI's libsluice.so where Gradle
# packs it.
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android \
  i686-linux-android
CARGO_NDK_PLATFORM=24 cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -t x86 \
  -o "$kotlin/src/main/jniLibs" build -p sluice-uniffi --release --lib
