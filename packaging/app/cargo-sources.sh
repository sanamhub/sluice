#!/usr/bin/env bash
# Writes cargo-sources.json, the vendored crates of the Flathub build, from the checkout it is run
# in:  packaging/app/cargo-sources.sh <output file>
# The build compiles the app (app/Cargo.lock) and the `sluice` command (Cargo.lock), so the file
# holds both lockfiles' crates, once each. The generator is flatpak-builder-tools'
# flatpak-cargo-generator.py at a pinned commit; jq joins the two outputs.
set -euo pipefail

out="$(realpath -m "$1")"
generator_commit="9d86d336a39b9af38b86f114b6ce5820fe260f91"
root="$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

python3 -m venv "$work/venv"
"$work/venv/bin/pip" install --quiet "aiohttp>=3.9.5,<4" "PyYAML>=6,<7" "tomlkit>=0.13.3,<1"
curl -fsSL -o "$work/flatpak-cargo-generator.py" \
  "https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$generator_commit/cargo/flatpak-cargo-generator.py"
"$work/venv/bin/python" "$work/flatpak-cargo-generator.py" "$root/app/Cargo.lock" -o "$work/app.json"
"$work/venv/bin/python" "$work/flatpak-cargo-generator.py" "$root/Cargo.lock" -o "$work/cli.json"
# A crate both lockfiles name has the same version and checksum, so its entries are identical.
jq -s 'add | unique_by([.dest, ."dest-filename"])' "$work/app.json" "$work/cli.json" > "$out"
