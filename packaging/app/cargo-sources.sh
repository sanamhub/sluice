#!/usr/bin/env bash
# Writes cargo-sources.json, the vendored crates of the Flathub build, from app/Cargo.lock of the
# checkout it is run in:  packaging/app/cargo-sources.sh <output file>
# The generator is flatpak-builder-tools' flatpak-cargo-generator.py at a pinned commit.
set -euo pipefail

out="$(realpath -m "$1")"
generator_commit="9d86d336a39b9af38b86f114b6ce5820fe260f91"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

python3 -m venv "$work/venv"
"$work/venv/bin/pip" install --quiet "aiohttp>=3.9.5,<4" "PyYAML>=6,<7" "tomlkit>=0.13.3,<1"
curl -fsSL -o "$work/flatpak-cargo-generator.py" \
  "https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$generator_commit/cargo/flatpak-cargo-generator.py"
"$work/venv/bin/python" "$work/flatpak-cargo-generator.py" "$(git rev-parse --show-toplevel)/app/Cargo.lock" -o "$out"
