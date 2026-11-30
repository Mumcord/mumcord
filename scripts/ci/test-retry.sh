#!/usr/bin/env bash
# Exercises scripts/ci/retry.sh with a command that fails a given number of times, without waiting.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# Fails until it has been called $FAILURES times, and records every call.
cat > "$work/flaky" <<'SH'
#!/usr/bin/env bash
echo "$*" >> "$CALLS"
calls=$(wc -l < "$CALLS")
((calls > FAILURES)) || exit 3
SH
chmod +x "$work/flaky"
export CALLS="$work/calls"

run() {
  local failures=$1 attempts=$2
  rm -f "$CALLS"
  FAILURES=$failures sh "$root/scripts/ci/retry.sh" "$attempts" 0 "$work/flaky" a 'b c' 2>/dev/null
}

check() {
  [[ $1 == "$2" ]] || { echo "FAIL: $3: expected '$2', got '$1'" >&2; exit 1; }
}

run 0 3 && status=0 || status=$?
check "$status" 0 "success at once: exit code"
check "$(wc -l < "$CALLS")" 1 "success at once: calls"
check "$(head -n 1 "$CALLS")" "a b c" "arguments are passed unchanged"

run 2 3 && status=0 || status=$?
check "$status" 0 "success on the last attempt: exit code"
check "$(wc -l < "$CALLS")" 3 "success on the last attempt: calls"

run 5 3 && status=0 || status=$?
check "$status" 3 "every attempt fails: the command's exit code"
check "$(wc -l < "$CALLS")" 3 "every attempt fails: calls"

sh "$root/scripts/ci/retry.sh" 3 0 2>/dev/null && status=0 || status=$?
check "$status" 2 "no command: usage error"
echo "retry.sh tests passed."
