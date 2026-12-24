#!/bin/bash
# Builds crates/window and crates/question in a Fedora 45 container with the host's Rust toolchain.
# Output: target/fedora/release/agentos and agentos-question (they run on the host).
set -e
REPO=$(cd "$(dirname "$0")/.." && pwd)
podman image exists agentos-build:45 || podman build -t agentos-build:45 -f "$REPO/scripts/Containerfile.build" "$REPO/scripts"
TC=$(rustc --print sysroot)
podman run --rm --security-opt label=disable -v "$REPO:$REPO" -v "$HOME/.cargo:$HOME/.cargo" -v "$TC:$TC:ro" \
  -e CARGO_HOME="$HOME/.cargo" -e PATH="$TC/bin:/usr/bin" -w "$REPO" agentos-build:45 \
  bash -c 'cargo build --release -p agentos-window --target-dir target/fedora "$@" && cargo build --release -p agentos-question --target-dir target/fedora "$@"' - "$@"
