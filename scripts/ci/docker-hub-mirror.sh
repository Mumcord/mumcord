#!/usr/bin/env bash
# Pulls the Docker Hub images of the test servers through Google's public mirror (mirror.gcr.io)
# and tags them with their Docker Hub names, so `docker compose up` finds them locally and never
# asks Docker Hub. Unauthenticated Docker Hub pulls are rate-limited per IP address, and the shared
# GitHub runners hit that limit ("toomanyrequests"), which stopped the test server from starting.
# An image the mirror lacks is pulled from Docker Hub as before.
#
# The daemon's configuration is left alone: restarting Docker to add the mirror as a registry
# mirror, as the first version of this script did, broke a live-server test (the shout in
# src-tauri/src/commands/whisper.rs) in the coverage job.
#
# Usage: scripts/ci/docker-hub-mirror.sh [IMAGE...]
# Without arguments: the Docker Hub images in testenv/docker-compose.yml.
set -euo pipefail
cd "$(dirname "$0")/../.."

if (($# > 0)); then
  images=("$@")
else
  mapfile -t images < <(sed -nE 's#^[[:space:]]*image:[[:space:]]*(mumblevoip/[^[:space:]]+)[[:space:]]*$#\1#p' \
    testenv/docker-compose.yml | sort -u)
fi

for image in "${images[@]}"; do
  if docker pull -q "mirror.gcr.io/$image" >/dev/null; then
    docker tag "mirror.gcr.io/$image" "$image"
    echo "$image: pulled from mirror.gcr.io"
  else
    echo "$image: not on mirror.gcr.io, pulling from Docker Hub" >&2
    docker pull -q "$image" >/dev/null
  fi
done
