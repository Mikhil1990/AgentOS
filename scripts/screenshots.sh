#!/bin/bash
# Pictures of the window for the README, light and dark, with made-up data only. Everything runs in a container
# without network, with its own home, D-Bus and screen; the history, settings and keyring of the user are not used.
# Build before: cargo build --release -p agentd && scripts/build-window.sh. OUT = another folder for the pictures.
set -e
REPO=$(cd "$(dirname "$0")/.." && pwd); OUT=${OUT:-$REPO/docs/screenshots}; mkdir -p "$OUT"
podman image exists agentos-screens:45 || podman build -q -t agentos-screens:45 -f "$REPO/scripts/screenshots/Containerfile" "$REPO/scripts/screenshots"
APP=$(mktemp -d); trap 'rm -r "$APP"' EXIT
cp "$REPO"/target/release/agentos-agentd "$REPO"/target/fedora/release/agentos "$APP"
for look in light dark; do
  timeout 100 podman run --rm --network none --memory 2g --userns=keep-id --tmpfs /home:mode=777 --security-opt label=disable --security-opt unmask=ALL --security-opt seccomp=unconfined \
    -v "$REPO/scripts/screenshots:/s:ro" -v "$APP:/app:ro" -v "$OUT:/out" agentos-screens:45 bash /s/in.sh $look &
done
wait
