#!/usr/bin/env bash
# Starts PipeWire, WirePlumber and pipewire-pulse with a silent sink and source, so the app on a
# runner without a sound card runs its real audio path (cpal's PipeWire host) during the smoke
# test's budget check. Runs inside the caller's D-Bus session; the daemons stay in the background.
set -euo pipefail

: "${XDG_RUNTIME_DIR:?XDG_RUNTIME_DIR must be set, the app finds the sound server there}"

pipewire >/dev/null 2>&1 &
for _ in $(seq 50); do pw-cli info 0 >/dev/null 2>&1 && break; sleep 0.1; done
pw-cli info 0 >/dev/null 2>&1 || { echo "PipeWire did not start" >&2; exit 1; }
# No Bluetooth: its logind module has no system bus on a runner and ends WirePlumber.
conf=$(mktemp)
sed '/bluetooth.lua/d' /usr/share/wireplumber/wireplumber.conf >"$conf"
wireplumber -c "$conf" >/dev/null 2>&1 &
pipewire-pulse >/dev/null 2>&1 &
pw-cli create-node adapter \
  '{ factory.name=support.null-audio-sink node.name=smoke-sink media.class=Audio/Sink object.linger=true audio.position=[FL FR] }' >/dev/null
pw-cli create-node adapter \
  '{ factory.name=support.null-audio-sink node.name=smoke-source media.class=Audio/Source/Virtual object.linger=true audio.position=[MONO] }' >/dev/null
for _ in $(seq 50); do [[ -S $XDG_RUNTIME_DIR/pulse/native ]] && break; sleep 0.1; done
echo "== PipeWire running in $XDG_RUNTIME_DIR with a silent sink and source"
