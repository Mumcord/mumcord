#!/bin/sh
# Runs a command until it succeeds, at most <attempts> times, waiting <delay> seconds after the
# first failure and twice as long after each further one:
#   scripts/ci/retry.sh <attempts> <delay> <command> [<argument> …]
# For the release steps that fail on a busy network service (Apple's timestamp server and
# notarization, the FreeBSD package mirrors), not for anything that fails the same way twice.
# POSIX sh, so it also runs in the FreeBSD VM. Exits with the command's last exit code.
set -u
attempts=${1:?attempts missing}
delay=${2:?delay missing}
shift 2
[ "$#" -gt 0 ] || { echo "retry.sh: command missing" >&2; exit 2; }
attempt=1
while :; do
  "$@" && exit 0
  status=$?
  if [ "$attempt" -ge "$attempts" ]; then
    echo "retry.sh: $1 failed $attempt times, giving up" >&2
    exit "$status"
  fi
  echo "retry.sh: $1 failed (exit code $status, attempt $attempt of $attempts); retrying in ${delay}s" >&2
  sleep "$delay"
  attempt=$((attempt + 1))
  delay=$((delay * 2))
done
