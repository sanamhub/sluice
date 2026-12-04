#!/usr/bin/env bash
# A real mount through FUSE: a folder is sent, mounted, listed, read in part and whole, and
# unmounted with Ctrl+C. Run by .github/workflows/mount.yml on Linux; needs fuse3 and a built
# `sluice` at $SLUICE.
set -euo pipefail
S=${SLUICE:?set SLUICE to the sluice binary}
W=$(mktemp -d)
trap 'kill "${SP:-}" "${MP:-}" 2>/dev/null || true; fusermount3 -u "$W/mnt" 2>/dev/null || true; rm -rf "$W"' EXIT
export SLUICE_HOME=$W/home
mkdir -p "$W/tree/sub" "$W/mnt"
head -c 20000000 /dev/urandom > "$W/tree/big.bin"
echo hello > "$W/tree/sub/hi.txt"
"$S" send --keep 5 "$W/tree" > "$W/send.out" 2>&1 &
SP=$!
for _ in $(seq 1 120); do grep -q sluice1 "$W/send.out" && break; sleep 0.5; done
T=$(grep -o 'sluice1[A-Za-z0-9]*' "$W/send.out" | head -1)
SLUICE_HOME=$W/home2 "$S" mount "$T" "$W/mnt" > "$W/mount.out" 2>&1 &
MP=$!
for _ in $(seq 1 120); do [ -e "$W/mnt/tree/sub/hi.txt" ] && break; sleep 0.5; done
[ "$(cat "$W/mnt/tree/sub/hi.txt")" = hello ]
[ "$(stat -c %s "$W/mnt/tree/big.bin")" = 20000000 ]
cmp <(dd if="$W/mnt/tree/big.bin" bs=4096 skip=3000 count=10 status=none) \
    <(dd if="$W/tree/big.bin" bs=4096 skip=3000 count=10 status=none)
cmp "$W/mnt/tree/big.bin" "$W/tree/big.bin"
if touch "$W/mnt/tree/new" 2>/dev/null; then echo "the mount accepted a write" >&2; exit 1; fi
kill -INT "$MP"
wait "$MP"
if mountpoint -q "$W/mnt"; then echo "still mounted after Ctrl+C" >&2; exit 1; fi
echo "mount: listed, read in part and whole, refused a write, unmounted"
