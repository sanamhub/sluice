#!/usr/bin/env bash
# Packs the Swift release files from what build-xcframework.sh wrote, into the folder <out>:
#
#   SluiceFFI.xcframework.zip         the binary target
#   SluiceFFI.xcframework.zip.sha256  its SwiftPM checksum
#   sluice-swift-<version>.zip        Package.swift and the Swift sources, with the binary target
#                                     taken from <url>, where the release serves the zip
#
# Usage: package-release.sh <version> <url> <out>
set -euo pipefail

version="$1"
url="$2"
out="$3"
swift="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

(cd "$swift" && ditto -c -k --sequesterRsrc --keepParent SluiceFFI.xcframework \
  "$out/SluiceFFI.xcframework.zip")
checksum="$(swift package compute-checksum "$out/SluiceFFI.xcframework.zip")"
echo "$checksum  SluiceFFI.xcframework.zip" > "$out/SluiceFFI.xcframework.zip.sha256"

# The checkout's manifest with the binary target by URL and checksum, and without the tests.
package="$(mktemp -d)/sluice-swift-$version"
mkdir -p "$package"
cp -R "$swift/Sources" "$package/"
local_target='.binaryTarget(name: "SluiceFFI", path: "SluiceFFI.xcframework")'
remote_target=".binaryTarget(name: \"SluiceFFI\", url: \"$url\", checksum: \"$checksum\")"
grep -qF "$local_target" "$swift/Package.swift"
sed -e "s|$local_target|$remote_target|" -e '/testTarget/d' "$swift/Package.swift" \
  > "$package/Package.swift"
grep -qF "$remote_target" "$package/Package.swift"
(cd "$(dirname "$package")" && zip -qr "$out/sluice-swift-$version.zip" "sluice-swift-$version")
