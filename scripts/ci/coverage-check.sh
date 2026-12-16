#!/usr/bin/env bash
# The coverage gates: fails when the Rust, UI or combined line coverage in a summary from
# scripts/ci/coverage-summary.sh drops below its floor in scripts/ci/coverage-floor.env (the
# ratchet), or when the summary has a patch result (scripts/ci/coverage-patch.sh, pull requests
# only) and fewer of the changed lines are covered than PATCH_FLOOR. The floors are the measured
# level; raise them when coverage goes up, never lower them to make a change pass (CONTRIBUTING.md,
# "Test coverage").
#
# Usage: scripts/ci/coverage-check.sh <summary.json> [<floor.env>]
set -euo pipefail
# A dot as the decimal separator, whatever the locale.
export LC_ALL=C

summary=$1
floors=${2:-"$(dirname "$0")/coverage-floor.env"}
# shellcheck source=coverage-floor.env
source "$floors"

read -r rust ui total < <(jq -r '
  def pct($c; $t): if $t == 0 then 0 else $c * 100 / $t end;
  ([.rust[].covered] | add // 0) as $rc | ([.rust[].total] | add // 0) as $rt |
  "\(pct($rc; $rt)) \(pct(.ui.covered; .ui.total)) \(pct($rc + .ui.covered; $rt + .ui.total))"
' "$summary")

status=0
check() {
  if awk -v value="$2" -v floor="$3" 'BEGIN { exit !(value < floor) }'; then
    printf '%s coverage %.1f %% is below its floor of %s %%\n' "$1" "$2" "$3" >&2
    status=1
  else
    printf '%s coverage %.1f %% (floor %s %%)\n' "$1" "$2" "$3"
  fi
}
check Rust "$rust" "$RUST_FLOOR"
check UI "$ui" "$UI_FLOOR"
check Combined "$total" "$TOTAL_FLOOR"

# A change without measured lines (docs, workflows, comments) has nothing to cover.
read -r patch_covered patch_total < <(jq -r '"\(.patch.covered // 0) \(.patch.total // 0)"' "$summary")
if (( patch_total > 0 )); then
  check "Changed lines" "$(awk -v c="$patch_covered" -v t="$patch_total" 'BEGIN { print c * 100 / t }')" "$PATCH_FLOOR"
fi
exit "$status"
