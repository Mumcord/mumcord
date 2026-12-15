#!/usr/bin/env bash
# Starts PipeWire, WirePlumber and pipewire-pulse with a silent sink and source as the defaults,
# so the app on a runner without a sound card runs its real audio path (cpal's PipeWire host)
# during the smoke test's budget check. Runs inside the caller's D-Bus session; the daemons stay
# in the background.
set -euo pipefail

: "${XDG_RUNTIME_DIR:?XDG_RUNTIME_DIR must be set, the app finds the sound server there}"
log="$XDG_RUNTIME_DIR/smoke-pipewire.log"
: >"$log"

fail() {
  echo "$1" >&2
  cat "$log" >&2
  exit 1
}

pipewire >>"$log" 2>&1 &
for _ in $(seq 50); do pw-cli info 0 >/dev/null 2>&1 && break; sleep 0.1; done
pw-cli info 0 >/dev/null 2>&1 || fail "PipeWire did not start"
# The session manager links streams to the nodes and sets the defaults the app opens.
wireplumber >>"$log" 2>&1 &
wireplumber_pid=$!
pipewire-pulse >>"$log" 2>&1 &
pw-cli create-node adapter \
  '{ factory.name=support.null-audio-sink node.name=smoke-sink media.class=Audio/Sink object.linger=true audio.position=[FL FR] }' >/dev/null
pw-cli create-node adapter \
  '{ factory.name=support.null-audio-sink node.name=smoke-source media.class=Audio/Source object.linger=true audio.position=[MONO] }' >/dev/null
# Pick them as the user's choice, which WirePlumber follows once the nodes exist.
for _ in $(seq 50); do pw-metadata -n default 0 >/dev/null 2>&1 && break; sleep 0.1; done
pw-metadata -n default 0 default.configured.audio.sink '{ "name": "smoke-sink" }' >/dev/null
pw-metadata -n default 0 default.configured.audio.source '{ "name": "smoke-source" }' >/dev/null
defaults_set() {
  local meta
  meta=$(pw-metadata -n default 0 2>/dev/null || true)
  grep -q "key:'default.audio.sink' value:'{\"name\":\"smoke-sink\"}'" <<<"$meta" &&
    grep -q "key:'default.audio.source' value:'{\"name\":\"smoke-source\"}'" <<<"$meta"
}
for _ in $(seq 100); do
  defaults_set && [[ -S $XDG_RUNTIME_DIR/pulse/native ]] && break
  sleep 0.1
done
kill -0 "$wireplumber_pid" 2>/dev/null || fail "WirePlumber exited"
defaults_set || fail "the silent sink and source did not become the defaults: $(pw-metadata -n default 0 2>&1)"
[[ -S $XDG_RUNTIME_DIR/pulse/native ]] || fail "pipewire-pulse did not open its socket"
echo "== PipeWire running in $XDG_RUNTIME_DIR with a silent sink and source as the defaults"
