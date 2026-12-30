#!/bin/bash
# Gets agent-browser (Apache-2.0, 26 MB): the service runs its own Firefox window with it (D75).
#   scripts/get-agent-browser.sh [file]     default: ~/.local/share/agentos/agent-browser
set -e
OUT=${1:-$HOME/.local/share/agentos/agent-browser}
VERSION=v0.45.1
SUM=02a8212b11c45807eea77cee4dd3cd394f5b7574106d3b7f9d289fc23b934603
mkdir -p "$(dirname "$OUT")"
trap 'rm -f "$OUT.new"' EXIT
curl -fL --retry 8 --retry-all-errors --speed-limit 5000 --speed-time 60 -o "$OUT.new" \
  "https://github.com/vercel-labs/agent-browser/releases/download/$VERSION/agent-browser-linux-x64"
echo "$SUM  $OUT.new" | sha256sum -c --quiet
chmod 755 "$OUT.new"
mv "$OUT.new" "$OUT"
echo "agent-browser: $OUT"
