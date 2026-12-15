#!/usr/bin/env bash
# Chaos scenarios (issue #910): server outage, 30 % packet loss and latency spikes during an
# active voice call, against the local testenv v15 only (crates/engine/tests/live_chaos.rs).
# Starts v15 when nothing answers on its port; a running server is left alone, because it is
# shared by all checkouts. Extra arguments go to the test binary, e.g. a test name filter:
#   scripts/chaos.sh latency
set -euo pipefail
cd "$(dirname "$0")/.."

port="${MUMCORD_PORT_BASE:-64738}"
if ! (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then
  testenv/up.sh v15
fi

MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --locked \
  --test live_chaos -- --ignored --test-threads=1 --nocapture "$@"
