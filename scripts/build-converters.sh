#!/bin/bash
# Builds the folder with the converters (about 1.6 GB) that the service runs in a sandbox.
#   scripts/build-converters.sh [folder]     default: ~/.local/share/agentos/converters
set -e
cd "$(dirname "$0")"
OUT=${1:-$HOME/.local/share/agentos/converters}
VERSION=v0.15.1
SUM=a6d077d0a95eed5a2eba715b2dae06be954f624ccbf85758a03f389ded33118c
KEEP=${XDG_CACHE_HOME:-$HOME/.cache}/agentos
WORK=$(mktemp -d); trap 'rm -rf "$WORK"' EXIT
mkdir -p "$KEEP" "$(dirname "$OUT")"
T=$KEEP/typst-$VERSION.tar.xz
echo "$SUM  $T" | sha256sum -c --status 2>/dev/null ||
  curl -fL --retry 8 --retry-all-errors --speed-limit 5000 --speed-time 60 -C - -o "$T" \
    "https://github.com/typst/typst/releases/download/$VERSION/typst-x86_64-unknown-linux-musl.tar.xz"
echo "$SUM  $T" | sha256sum -c --quiet
tar -xJf "$T" -C "$WORK" --strip-components=1
cp Containerfile.convert "$WORK/Containerfile"
podman build -q -t localhost/agentos-convert:45 "$WORK" >/dev/null
C=$(podman create localhost/agentos-convert:45)
rm -rf "$OUT.new"; mkdir "$OUT.new"
podman export "$C" | tar -x -C "$OUT.new" --no-same-owner
podman rm "$C" >/dev/null
# The old one goes only when the new one is complete.
if [ -e "$OUT" ]; then chmod -R u+w "$OUT"; rm -rf "$OUT"; fi
mv "$OUT.new" "$OUT"
echo "Converters: $OUT"
