#!/bin/bash
# Runs the full-disk test of agentd on a 2 MB disk inside a container.
set -e
cd "$(dirname "$0")/.."
T=$(cargo test -p agentd --no-run --message-format=short 2>&1 | sed -n 's/.*(\(.*agentos_agentd-[^)]*\))$/\1/p')
exec podman run --rm --security-opt label=disable -v "$(realpath "$T"):/t:ro" --tmpfs /small:size=2m -e HOME=/small -e AGENTOS_TEST_SMALL_DISK=/small \
  registry.fedoraproject.org/fedora:45 /t a_full_disk --nocapture
