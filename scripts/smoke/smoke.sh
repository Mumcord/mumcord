#!/usr/bin/env bash
# Packaging smoke test (AC-1.30): starts an installed/unpacked Mumcord build and checks that it
# connects to a local Mumble test server.
#
#   scripts/smoke/smoke.sh --app <app> --seed <mumcord-smoke-seed> --bot <mumbot> [--port N]
#
#   --app   Linux: the AppImage (or binary); FreeBSD: installed binary; Windows: Mumcord.exe; macOS: Mumcord.app
#   --seed  built scripts/smoke/seed binary
#   --bot   mumbot binary (scripts/fetch-mumbot.sh)
#   --observer  native mumcord-smoke-observe binary instead of mumbot (FreeBSD)
#   --port  test server port (default 64738)
#   --version  require this exact display version in the app's startup log
#   --start-only  no server available: only check that the app starts and keeps running
#                 (no --seed/--bot needed; the connect part then belongs on the manual checklist)
#   --portable    Windows: the app is the portable Mumcord.exe (with the `portable` marker), so
#                 its data and logs are in MumcordData next to it (issue #181)
#   --budgets     Linux: after the connect, stay in the call idle and check the performance
#                 budgets in scripts/smoke/budgets.env (issue #911; SMOKE_BUDGETS names another
#                 file); needs a sound server (scripts/smoke/start-pipewire.sh) so the audio
#                 pipeline runs
#
# Steps: seed a profile (identity in the OS secure storage, wizard done, saved server with its
# certificate trusted) → start the app with a mumble:// link to that server → pass when the app
# log shows "connected" with a server_id AND a second client sees the app's user on the server.
#
# The seed step replaces the identity in the OS secure storage, so the script only runs when
# CI is set or --allow-identity-overwrite is given (use a throwaway keyring/profile locally).
# Runs in bash on Linux, FreeBSD, macOS and Windows (Git Bash).
set -euo pipefail

port=64738
app="" seed="" bot="" observer="" allow_overwrite="" start_only="" portable="" expected_version="" budgets=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --app) app=$2; shift 2 ;;
    --seed) seed=$2; shift 2 ;;
    --bot) bot=$2; shift 2 ;;
    --observer) observer=$2; shift 2 ;;
    --port) port=$2; shift 2 ;;
    --version) expected_version=$2; shift 2 ;;
    --allow-identity-overwrite) allow_overwrite=1; shift ;;
    --start-only) start_only=1; shift ;;
    --portable) portable=1; shift ;;
    --budgets) budgets=1; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[[ -n $app ]] || { echo "--app is required" >&2; exit 2; }
[[ -n $start_only || (-n $seed && (-n $bot || -n $observer)) ]] || { echo "--seed and --bot (or --observer) are required" >&2; exit 2; }
if [[ -z $start_only && -z ${CI:-} && -z $allow_overwrite ]]; then
  echo "refusing to overwrite the stored identity outside CI (pass --allow-identity-overwrite)" >&2
  exit 2
fi

readonly identifier=app.mumcord.client
readonly username=SmokeTester
readonly url="mumble://127.0.0.1:${port}/"
readonly timeout_secs=${SMOKE_TIMEOUT:-120}

# Tauri's app_data_dir / app_log_dir per OS.
case "$(uname -s)" in
  Linux | FreeBSD)
    os=unix
    data_dir="${XDG_DATA_HOME:-$HOME/.local/share}/$identifier"
    log_dir="$data_dir/logs"
    ;;
  Darwin)
    os=macos
    data_dir="$HOME/Library/Application Support/$identifier"
    log_dir="$HOME/Library/Logs/$identifier"
    ;;
  MINGW* | MSYS* | CYGWIN*)
    os=windows
    data_dir="$(cygpath -u "$APPDATA")/$identifier"
    log_dir="$(cygpath -u "$LOCALAPPDATA")/$identifier/logs"
    ;;
  *) echo "unsupported OS: $(uname -s)" >&2; exit 2 ;;
esac
if [[ -n $budgets && $(uname -s) != Linux ]]; then
  echo "--budgets is Linux only (memory is read from /proc)" >&2
  exit 2
fi
if [[ -n $portable ]]; then
  [[ $os == windows ]] || { echo "--portable is Windows only" >&2; exit 2; }
  data_dir="$(dirname "$app")/MumcordData/data"
  log_dir="$(dirname "$app")/MumcordData/logs"
fi

native_path() {
  if [[ $os == windows ]]; then cygpath -m "$1"; else printf '%s' "$1"; fi
}

if [[ -e "$data_dir/mumcord.sqlite3" ]]; then
  echo "a Mumcord profile already exists in $data_dir; use a fresh profile" >&2
  exit 2
fi

work=$(mktemp -d)
export MUMCORD_BOT_DATA="$work/bot"
app_pid=""

# shellcheck disable=SC2329 # only reached through cleanup, which the EXIT trap invokes
stop_app() {
  case $os in
    unix) [[ -n $app_pid ]] && kill "$app_pid" 2>/dev/null || true ;;
    macos) pkill -x Mumcord 2>/dev/null || pkill -x mumcord 2>/dev/null || true ;;
    windows) MSYS2_ARG_CONV_EXCL="*" taskkill /F /IM "$(basename "$app")" >/dev/null 2>&1 || true ;;
  esac
}

show_logs() {
  echo "== app log (no chat contents or secrets by design, see crates/engine/src/diag.rs)"
  cat "$log_dir"/* 2>/dev/null | tail -n 80 || echo "(no log in $log_dir)"
  [[ -s $work/app.out ]] && { echo "== app stdout/stderr"; tail -n 40 "$work/app.out"; }
  return 0
}

# macOS: the seed tool and the app are different programs, so a keychain item the seed creates
# belongs to the seed, and the app gets an "allow access" prompt for it. Nobody can answer that
# on a runner, and for a Developer-ID-signed app (release build) it blocks the identity read and
# the connect for good. So the smoke runs on its own temporary keychain (made the default, where
# the keyring crate stores items), with the identity items created up front for any app and
# opened for Apple tools, unsigned/ad hoc programs and the app's team. The seed only replaces
# their data, which keeps that access. The keychain password is random and lives only here.
mac_keychain=""
mac_default_before=""
mac_search_before=()

unquote() {
  sed -e 's/^[[:space:]]*"//' -e 's/"[[:space:]]*$//'
}

mac_cdhash() {
  codesign -dv --verbose=4 "$1" 2>&1 | sed -n 's/^CDHash=//p'
}

prepare_mac_keychain() {
  local pw team partitions line hash
  pw=$(openssl rand -hex 32)
  mac_default_before=$(security default-keychain -d user | unquote)
  while IFS= read -r line; do
    mac_search_before+=("$line")
  done < <(security list-keychains -d user | unquote)
  mac_keychain="$work/smoke.keychain-db"
  security create-keychain -p "$pw" "$mac_keychain"
  security set-keychain-settings "$mac_keychain" # no auto-lock during the run
  security unlock-keychain -p "$pw" "$mac_keychain"
  security list-keychains -d user -s "$mac_keychain" "${mac_search_before[@]}"
  security default-keychain -d user -s "$mac_keychain"
  # The first identity of a fresh profile has id 1 (checked after seeding). Its PKCS#12 fits
  # one chunk on macOS; the count must parse, as the seed reads it before writing.
  security add-generic-password -A -s "$identifier" -a identity/1/count -w 1 "$mac_keychain"
  security add-generic-password -A -s "$identifier" -a identity/1/0 -w placeholder "$mac_keychain"
  partitions="apple-tool:,apple:,unsigned:"
  team=$(codesign -dv "$app" 2>&1 | sed -n 's/^TeamIdentifier=//p')
  if [[ -n $team && $team != "not set" ]]; then partitions+=",teamid:$team"; fi
  # Ad hoc signatures (test builds, the seed tool) are identified by their code hash.
  for hash in "$(mac_cdhash "$app")" "$(mac_cdhash "$seed")"; do
    if [[ -n $hash ]]; then partitions+=",cdhash:$hash"; fi
  done
  echo "== temporary keychain for the smoke, partitions: $partitions"
  security set-generic-password-partition-list -S "$partitions" -s "$identifier" -k "$pw" \
    "$mac_keychain" >/dev/null
}

# shellcheck disable=SC2329 # only reached through cleanup, which the EXIT trap invokes
restore_mac_keychain() {
  [[ -n $mac_keychain ]] || return 0
  if [[ -n $mac_default_before ]]; then security default-keychain -d user -s "$mac_default_before" || true; fi
  security list-keychains -d user -s "${mac_search_before[@]}" || true
  security delete-keychain "$mac_keychain" || true
}

# shellcheck disable=SC2329 # only invoked through the EXIT trap
cleanup() {
  stop_app
  if [[ $os == macos ]]; then restore_mac_keychain; fi
  rm -rf "$work"
}
trap cleanup EXIT

start_app() {
  echo "== starting $app $*"
  case $os in
    macos)
      # A link reaches the app as an Apple "open URL" event, as with a browser click.
      open -a "$app" "$@" >"$work/app.out" 2>&1
      ;;
    *)
      "$app" "$@" >"$work/app.out" 2>&1 &
      app_pid=$!
      ;;
  esac
}

app_running() {
  case $os in
    macos) pgrep -x Mumcord >/dev/null || pgrep -x mumcord >/dev/null ;;
    *) kill -0 "$app_pid" 2>/dev/null ;;
  esac
}

version_ok() {
  [[ -z $expected_version ]] && return 0
  # Compare a whole field, not a substring: 0.8.0 must not accept 0.8.0-rc.1 or 0.8.0-dev.
  awk -v expected="version=$expected_version" '
    /Mumcord starting/ { for (i = 1; i <= NF; i++) if ($i == expected) found = 1 }
    END { exit !found }
  ' "$log_dir"/*
}

if [[ -n $start_only ]]; then
  start_app
  sleep 20
  if app_running && compgen -G "$log_dir/*" >/dev/null && version_ok; then
    echo "== PASS (start only): app is running and writes its log; connect is a manual check"
    exit 0
  fi
  echo "== FAIL: app not running or no log after 20 s" >&2
  show_logs
  exit 1
fi

if [[ $os == macos ]]; then prepare_mac_keychain; fi

echo "== seeding profile in $data_dir"
seeded=$("$seed" "$(native_path "$data_dir")" "$port" "$username")
echo "$seeded"
if [[ $os == macos && $seeded != *"identity_id=1 "* ]]; then
  echo "the seeded identity is not id 1, so its keychain items were not prepared: $seeded" >&2
  exit 1
fi

# The second client waits (up to the timeout) for the app's user to appear; start it first.
if [[ -n $observer ]]; then
  echo "== waiting for $username with the native observer"
  "$observer" "$port" "$username" "$timeout_secs" >"$work/bot.out" 2>&1 &
else
  echo "== waiting for $username with mumbot"
  "$bot" --port "$port" --name SmokeBot --timeout "$timeout_secs" expect user "$username" \
    >"$work/bot.out" 2>&1 &
fi
bot_pid=$!

start_app "$url"

log_ok=""
for ((i = 0; i < timeout_secs; i++)); do
  if grep -qsE '(^|[^a-z])connected([^a-z]|$).*server_id' "$log_dir"/*; then
    log_ok=1
    break
  fi
  if ((i > 10)) && ! app_running; then
    echo "app exited early" >&2
    break
  fi
  sleep 1
done

bot_ok=""
if wait "$bot_pid"; then bot_ok=1; fi
cat "$work/bot.out"

if ! [[ -n $log_ok && -n $bot_ok ]] || ! version_ok; then
  echo "== FAIL: app log connected=${log_ok:-no}, bot saw user=${bot_ok:-no}, expected version=${expected_version:-unchecked}" >&2
  show_logs
  exit 1
fi
echo "== PASS: app started and connected (log + bot)"
[[ -n $budgets ]] || exit 0

# Performance budgets (issue #911): the app stays in the call without anyone talking.
# shellcheck source=budgets.env
source "${SMOKE_BUDGETS:-$(dirname "$0")/budgets.env}"
# The AppImage runtime starts the app as a child (through AppRun), so find the process named
# mumcord among the started program and its descendants.
find_mumcord() {
  local queue=("$app_pid") pid
  while ((${#queue[@]})); do
    pid=${queue[0]}
    queue=("${queue[@]:1}")
    if [[ $(cat "/proc/$pid/comm" 2>/dev/null) == mumcord ]]; then
      echo "$pid"
      return
    fi
    # shellcheck disable=SC2207 # pids never contain spaces
    queue+=($(pgrep -P "$pid" || true))
  done
}
mumcord_pid=$(find_mumcord)
[[ -n $mumcord_pid ]] || { echo "== FAIL: no mumcord process found for the budget check" >&2; exit 1; }
echo "== idle call: ${IDLE_WARMUP_SECS} s warm-up, then ${IDLE_CALL_SECS} s of memory samples"
sleep "$IDLE_WARMUP_SECS"
samples="$work/rss.txt"
: >"$samples"
start=$SECONDS
while ((SECONDS - start <= IDLE_CALL_SECS)); do
  app_running || { echo "== FAIL: the app exited during the idle call" >&2; show_logs; exit 1; }
  rss_kb=$(awk '/^VmRSS:/ { print $2 }' "/proc/$mumcord_pid/status")
  echo "$((SECONDS - start)) $rss_kb" >>"$samples"
  sleep "$MEMORY_SAMPLE_SECS"
done
sleep 6 # the app writes its log in batches every 5 s (FR-12.1)

failed=""
# Least-squares slope of resident memory over time, so one sample's noise does not decide it.
growth=$(awk '{ n++; sx += $1; sy += $2; sxx += $1 * $1; sxy += $1 * $2 }
  END { d = n * sxx - sx * sx; if (n < 2 || d == 0) exit 1; printf "%d", (n * sxy - sx * sy) / d * 3600 }' "$samples")
first_kb=$(head -n 1 "$samples" | cut -d" " -f2)
last_kb=$(tail -n 1 "$samples" | cut -d" " -f2)
echo "== memory: ${first_kb} kB -> ${last_kb} kB, growth ${growth} kB/hour (budget ${MEMORY_GROWTH_BUDGET_KB_PER_HOUR} kB/hour)"
if ((growth > MEMORY_GROWTH_BUDGET_KB_PER_HOUR)); then
  echo "== FAIL: memory grows ${growth} kB/hour in an idle call, budget ${MEMORY_GROWTH_BUDGET_KB_PER_HOUR} kB/hour" >&2
  failed=1
fi

# The last "audio processing times" line covers the whole call so far.
times=$(grep -hs 'audio processing times' "$log_dir"/* | tail -n 1 || true)
field() { sed -nE "s/.*[^a-z_]$1=([0-9]+).*/\1/p" <<<"$times"; }
frames=$(field capture_frame_count) capture_p99=$(field capture_p99_us) mix_p99=$(field mix_p99_us)
if [[ -z $frames || $frames -eq 0 || -z $capture_p99 || -z $mix_p99 ]]; then
  echo "== FAIL: no audio processing times in the app log; did the audio pipeline run?" >&2
  failed=1
else
  p99=$((capture_p99 > mix_p99 ? capture_p99 : mix_p99))
  echo "== audio processing p99: ${p99} µs (capture ${capture_p99} µs, mix ${mix_p99} µs, ${frames} frames; budget ${AUDIO_P99_BUDGET_US} µs)"
  if ((p99 > AUDIO_P99_BUDGET_US)); then
    echo "== FAIL: audio processing p99 ${p99} µs per 10 ms frame, budget ${AUDIO_P99_BUDGET_US} µs" >&2
    failed=1
  fi
fi
if [[ -n $failed ]]; then
  show_logs
  exit 1
fi
echo "== PASS: performance budgets"
