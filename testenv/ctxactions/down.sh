#!/bin/bash
# Usage: testenv/ctxactions/down.sh   (stops the context-action test script; v15 keeps running)
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=testenv/env.sh
. ./env.sh
PUID=$(id -u) PGID=$(id -g) SUPERUSER_PASSWORD="${SUPERUSER_PASSWORD:-x}" docker compose --profile ctxactions rm -sf ctxactions
