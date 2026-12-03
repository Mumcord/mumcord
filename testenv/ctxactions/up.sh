#!/bin/bash
# Usage: testenv/ctxactions/up.sh   (needs v15 up; starts the context-action test script, spec 24)
# Control endpoint: http://127.0.0.1:$PORT_CTXACTIONS (64760 by default), loopback only.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=testenv/env.sh
. ./env.sh
[ -f .env ] || { echo "missing testenv/.env - run: cp testenv/.env.example testenv/.env" >&2; exit 1; }
PUID=$(id -u) PGID=$(id -g) docker compose --profile ctxactions up -d --build --force-recreate --no-deps ctxactions
for _ in $(seq 60); do
  if curl -fsS "http://127.0.0.1:$PORT_CTXACTIONS/health" >/dev/null 2>&1; then exit 0; fi
  sleep 1
done
echo "the ctxactions script did not answer on 127.0.0.1:$PORT_CTXACTIONS within 60s" >&2
docker compose --profile ctxactions logs --tail 20 ctxactions >&2
exit 1
