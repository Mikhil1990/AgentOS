#!/bin/bash
# Gets Himalaya (email, 24 MB) and Calendula (calendar, 17 MB), both MIT or Apache-2.0 (D77, D78).
#   scripts/get-pim-tools.sh [folder]     default: ~/.local/share/agentos
set -e
OUT=${1:-$HOME/.local/share/agentos}
mkdir -p "$OUT"
TMP=$(mktemp -d "$OUT/.get-XXXXXX")
trap 'rm -rf "$TMP"' EXIT
get() { # name version checksum
  curl -fL --retry 8 --retry-all-errors --speed-limit 5000 --speed-time 60 -o "$TMP/$1.tgz" \
    "https://github.com/pimalaya/$1/releases/download/$2/$1.x86_64-linux.tgz"
  echo "$3  $TMP/$1.tgz" | sha256sum -c --quiet
  mkdir "$TMP/$1"
  tar -xzf "$TMP/$1.tgz" -C "$TMP/$1"
  install -m755 "$(find "$TMP/$1" -type f -name "$1" | head -1)" "$OUT/$1.new"
  mv "$OUT/$1.new" "$OUT/$1"
  echo "$1: $OUT/$1"
}
get himalaya v3.0.0 508514408465f03578b36d2c57e7ad5bbcfd023193931d7524a3a36664a2128b
get calendula v1.0.0 e54d1b909e5100d8ab074c84f30a9252c22e69ce06af85def9ef8f5c076e0472
