#!/usr/bin/env bash
# Writes the store files of one desktop app release from the templates beside this script:
#   <out>/winget/        the three winget manifests (sanamhub.SluiceApp)
#   <out>/flatpak/       the Flathub manifest, AppStream metainfo and .desktop file
#   <out>/msix/          AppxManifest.xml
#
# render.sh --version 0.3.0 --sums SHA256SUMS --commit <sha> --date 2026-12-09 --out <dir>
#          [--flatpak-source <dir>]
#
# --sums is the release's SHA256SUMS asset. --commit is the commit the tag app-v<version> points
# at; the Flathub manifest pins it and the screenshots are read at it. --flatpak-source builds the
# Flathub manifest from a checked-out tree instead of the tag, which is how CI builds it before a
# tag exists. The MSIX identity comes from MSIX_IDENTITY_NAME, MSIX_PUBLISHER and
# MSIX_PUBLISHER_DISPLAY_NAME; without them the values are placeholders that Partner Center rejects.
set -euo pipefail
# Bash 5.2 reads an `&` in a replacement as the matched text; a value here is always literal.
shopt -u patsub_replacement 2>/dev/null || true

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
version="" sums="" commit="" date="" out="" local_source=""
while [ $# -gt 0 ]; do
  case "$1" in
    --version) version="$2" ;;
    --sums) sums="$2" ;;
    --commit) commit="$2" ;;
    --date) date="$2" ;;
    --out) out="$2" ;;
    --flatpak-source) local_source="$2" ;;
    *) echo "render.sh: unknown argument $1" >&2; exit 2 ;;
  esac
  shift 2
done
for name in version sums commit date out; do
  [ -n "${!name}" ] || { echo "render.sh: --${name} is required" >&2; exit 2; }
done
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || {
  echo "render.sh: $version is not x.y.z; a Store version has four numbers and no suffix" >&2; exit 2; }
[[ "$commit" =~ ^[0-9a-f]{40}$ ]] || { echo "render.sh: --commit is not a full sha" >&2; exit 2; }

installer="sluice-app_${version}_x64-setup.exe"
sha256="$(awk -v name="$installer" '$2 == name || $2 == "*" name { print toupper($1) }' "$sums")"
[[ "$sha256" =~ ^[0-9A-F]{64}$ ]] || { echo "render.sh: $sums has no checksum for $installer" >&2; exit 1; }

if [ -n "$local_source" ]; then
  source_block="      - type: dir
        path: $local_source"
else
  source_block="      - type: git
        url: https://github.com/sanamhub/sluice.git
        tag: app-v$version
        commit: $commit"
fi

# A value placed in the AppxManifest, which is XML.
xml_escape() {
  local v="$1"
  v="${v//&/&amp;}"
  v="${v//</&lt;}"
  v="${v//>/&gt;}"
  v="${v//\"/&quot;}"
  printf '%s' "${v//\x27/&apos;}"
}

# Replaces each @NAME@ in a template with the value of the shell variable of that name.
fill() {
  local text
  text="$(cat "$1"; printf x)"
  text="${text%x}"
  text="${text//@VERSION@/$version}"
  text="${text//@SHA256@/$sha256}"
  text="${text//@COMMIT@/$commit}"
  text="${text//@DATE@/$date}"
  text="${text//@SOURCE@/$source_block}"
  text="${text//@MSIX_VERSION@/$version.0}"
  text="${text//@IDENTITY_NAME@/$(xml_escape "${MSIX_IDENTITY_NAME:-PLACEHOLDER.Sluice}")}"
  text="${text//@PUBLISHER@/$(xml_escape "${MSIX_PUBLISHER:-CN=00000000-0000-0000-0000-000000000000}")}"
  text="${text//@PUBLISHER_DISPLAY_NAME@/$(xml_escape "${MSIX_PUBLISHER_DISPLAY_NAME:-Placeholder Publisher}")}"
  printf '%s' "$text"
}

mkdir -p "$out/winget" "$out/flatpak" "$out/msix"
for t in sanamhub.SluiceApp sanamhub.SluiceApp.installer sanamhub.SluiceApp.locale.en-US; do
  fill "$here/winget/$t.yaml.in" > "$out/winget/$t.yaml"
done
fill "$here/flatpak/io.github.sanamhub.Sluice.yml.in" > "$out/flatpak/io.github.sanamhub.Sluice.yml"
fill "$here/flatpak/io.github.sanamhub.Sluice.metainfo.xml.in" > "$out/flatpak/io.github.sanamhub.Sluice.metainfo.xml"
cp "$here/flatpak/io.github.sanamhub.Sluice.desktop" "$out/flatpak/"
fill "$here/msix/AppxManifest.xml.in" > "$out/msix/AppxManifest.xml"
