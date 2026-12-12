#!/usr/bin/env bash
# Builds sdk/swift/SluiceFFI.xcframework, the static library for iOS, the iOS simulator and macOS,
# and writes the Swift UniFFI generates to sdk/swift/Sources/Sluice. Runs on macOS with Xcode.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
swift="$root/sdk/swift"
cd "$root"

# The floors of Package.swift, so no object file asks for a newer system than the package does.
export IPHONEOS_DEPLOYMENT_TARGET=15.0
export MACOSX_DEPLOYMENT_TARGET=12.0

targets=(aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios aarch64-apple-darwin
  x86_64-apple-darwin)
rustup target add "${targets[@]}"
for target in "${targets[@]}"; do
  cargo build -p sluice-uniffi --release --lib --target "$target"
done

work="$root/target/xcframework"
rm -rf "$work" "$swift/SluiceFFI.xcframework" "$swift/Sources"
mkdir -p "$work/headers" "$work/ios-simulator" "$work/macos" "$swift/Sources/Sluice"

cargo run -p sluice-uniffi --release --features cli --bin uniffi-bindgen -- \
  generate --library target/aarch64-apple-darwin/release/libsluice.dylib --language swift \
  --out-dir "$work/generated"
cp "$work/generated/SluiceFFI.h" "$work/headers/"
# An XCFramework's headers carry their module map under this one name.
cp "$work/generated/SluiceFFI.modulemap" "$work/headers/module.modulemap"
cp "$work/generated/"*.swift "$swift/Sources/Sluice/"

# One library per platform: the simulator and macOS each join their two architectures.
lipo -create target/aarch64-apple-ios-sim/release/libsluice.a \
  target/x86_64-apple-ios/release/libsluice.a -output "$work/ios-simulator/libsluice.a"
lipo -create target/aarch64-apple-darwin/release/libsluice.a \
  target/x86_64-apple-darwin/release/libsluice.a -output "$work/macos/libsluice.a"

xcodebuild -create-xcframework \
  -library target/aarch64-apple-ios/release/libsluice.a -headers "$work/headers" \
  -library "$work/ios-simulator/libsluice.a" -headers "$work/headers" \
  -library "$work/macos/libsluice.a" -headers "$work/headers" \
  -output "$swift/SluiceFFI.xcframework"
