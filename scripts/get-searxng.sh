#!/bin/bash
# Gets SearXNG (web search, AGPL-3.0, 290 MB) as a container image, in a fixed version (D82). It runs only
# while a search needs it. Afterwards name the printed image in the settings (`searxng`).
set -e
IMAGE=docker.io/searxng/searxng@sha256:1fa5cf15cee68f62cfd89b1a778e16f9177a02e39d5fc7c7674a311b2377688d
unset XDG_DATA_HOME
podman image exists "$IMAGE" || podman pull -q "$IMAGE"
echo "searxng: $IMAGE"
