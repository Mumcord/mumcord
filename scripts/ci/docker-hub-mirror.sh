#!/usr/bin/env bash
# Makes the runner's Docker daemon pull Docker Hub images through Google's public mirror
# (mirror.gcr.io). Unauthenticated Docker Hub pulls are rate-limited per IP address, and the
# shared GitHub runners hit that limit ("toomanyrequests"), which stopped the test server
# (mumblevoip/mumble-server) from starting. An image the mirror lacks still comes from Docker Hub;
# other registries (GHCR) are not affected. Run it before anything that starts containers: the
# daemon restarts.
set -euo pipefail

config=/etc/docker/daemon.json
current='{}'
if sudo test -s "$config"; then
  current=$(sudo cat "$config")
fi
jq '."registry-mirrors" = ["https://mirror.gcr.io"]' <<<"$current" | sudo tee "$config" >/dev/null
sudo systemctl restart docker
echo "Docker Hub mirrors: $(docker info --format '{{.RegistryConfig.Mirrors}}')"
