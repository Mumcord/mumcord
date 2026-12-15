#!/usr/bin/env bash
# Turns the Rust and UI lcov reports into coverage/summary.json: covered and total lines per Rust
# crate and for the UI. Lines are what both tools count as executable statements, so the numbers
# are comparable and add up to the combined figure (CONTRIBUTING.md, "Test coverage").
#
# Usage: scripts/ci/coverage-summary.sh <rust.lcov> <ui.lcov> <out.json>
# Paths in the reports may be absolute; everything outside this repository is ignored.
set -euo pipefail

rust_lcov=$1
ui_lcov=$2
out=$3
root="$(cd "$(dirname "$0")/../.." && pwd)/"

# Prints "<part> <covered> <total>" for every source file of an lcov report. A Rust file belongs
# to the crate whose folder contains it (crates/<name>, tools/<name>, src-tauri).
per_file() {
  awk -v root="$root" -v kind="$2" '
    /^SF:/ {
      path = substr($0, 4)
      if (index(path, root) == 1) path = substr(path, length(root) + 1)
      part = ""
      if (kind == "ui") part = "ui"
      else if (path ~ /^(crates|tools)\/[^\/]+\//) { split(path, p, "/"); part = p[2] }
      else if (path ~ /^src-tauri\//) part = "src-tauri"
    }
    /^LH:/ { lh = substr($0, 4) }
    /^LF:/ { lf = substr($0, 4) }
    /^end_of_record/ { if (part != "") print part, lh, lf; part = ""; lh = 0; lf = 0 }
  ' "$1"
}

{
  per_file "$rust_lcov" rust
  per_file "$ui_lcov" ui
} | awk '
  { covered[$1] += $2; total[$1] += $3 }
  END {
    printf "{\"rust\":{"
    n = 0
    for (part in total) if (part != "ui") names[++n] = part
    # Sorted, so the JSON and the table are stable between runs.
    for (i = 1; i <= n; i++) for (j = i + 1; j <= n; j++) if (names[j] < names[i]) { t = names[i]; names[i] = names[j]; names[j] = t }
    for (i = 1; i <= n; i++) printf "%s\"%s\":{\"covered\":%d,\"total\":%d}", (i > 1 ? "," : ""), names[i], covered[names[i]], total[names[i]]
    printf "},\"ui\":{\"covered\":%d,\"total\":%d}}\n", covered["ui"], total["ui"]
  }
' > "$out"
