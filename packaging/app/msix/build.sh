#!/usr/bin/env bash
# Packs an unsigned .msix from a release build, on Windows with the Windows SDK:
#   build.sh <version> <dir with sluice-app.exe and sluice.exe> <out dir>
# The Store signs the package when it is submitted, so nothing here holds a certificate. The identity
# comes from MSIX_IDENTITY_NAME, MSIX_PUBLISHER and MSIX_PUBLISHER_DISPLAY_NAME (see render.sh).
set -euo pipefail

version="$1" binaries="$2" out="$3"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../.." && pwd)"

# The newest Windows SDK's makeappx.
makeappx="$(find "/c/Program Files (x86)/Windows Kits/10/bin" -path "*/x64/makeappx.exe" | sort -V | tail -n 1 || true)"
[ -n "$makeappx" ] || { echo "build.sh: makeappx.exe not found under the Windows SDK; install the SDK" >&2; exit 1; }

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/Assets" "$out"

sums="$stage/SHA256SUMS"
printf '%064d  sluice-app_%s_x64-setup.exe\n' 0 "$version" > "$sums"
"$here/../render.sh" --version "$version" --sums "$sums" --commit "$(printf '%040d' 0)" \
  --date "$(date -u +%F)" --out "$stage/rendered"

cp "$stage/rendered/msix/AppxManifest.xml" "$stage/AppxManifest.xml"
cp "$binaries/sluice-app.exe" "$binaries/sluice.exe" "$stage/"
for logo in StoreLogo Square44x44Logo Square71x71Logo Square150x150Logo; do
  cp "$root/app/icons/$logo.png" "$stage/Assets/"
done
rm -rf "$stage/rendered" "$sums"

MSYS2_ARG_CONV_EXCL="*" "$makeappx" pack /o /d "$(cygpath -w "$stage")" /p "$(cygpath -w "$out/sluice-app_${version}_x64.msix")"
