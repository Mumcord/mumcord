#!/usr/bin/env bash
# Patch coverage: how many of the lines a change adds or modifies are covered by the tests. Reads
# the Rust and UI lcov reports and a unified diff of the change (`git diff --unified=0`), and writes
# the result as JSON: covered and total changed lines, and the uncovered ones as line ranges per
# file. Only lines that the lcov reports list as executable count; comments, blank lines, files that
# are not measured and files excluded in scripts/ci/coverage-exclude.txt do not (CONTRIBUTING.md,
# "Test coverage").
#
# Usage: scripts/ci/coverage-patch.sh <rust.lcov> <ui.lcov> <diff> <out.json>
# Paths in the reports may be absolute; everything outside this repository is ignored. The UI
# report's paths are relative to ui/, the diff's to the repository root.
set -euo pipefail

rust_lcov=$1
ui_lcov=$2
diff=$3
out=$4
root="$(cd "$(dirname "$0")/../.." && pwd)/"
# The pull request comment stays short; the job log has the full list.
max_files=${COVERAGE_PATCH_MAX_FILES:-20}
max_ranges=${COVERAGE_PATCH_MAX_RANGES:-10}

# "<file> <line>" for every line the diff adds or changes, from the new side of each hunk.
changed_lines() {
  awk '
    /^\+\+\+ / {
      file = substr($0, 5)
      if (file == "/dev/null") file = ""
      else sub(/^b\//, "", file)
      next
    }
    /^@@ / && file != "" {
      split($3, new, ",")
      start = substr(new[1], 2) + 0
      count = (2 in new) ? new[2] + 0 : 1
      for (i = 0; i < count; i++) print file, start + i
    }
  ' "$1"
}

# "<file> <line> <hits>" for every executable line of an lcov report, paths relative to the root.
lcov_lines() {
  awk -v root="$root" -v prefix="$2" '
    /^SF:/ {
      file = substr($0, 4)
      if (index(file, root) == 1) file = substr(file, length(root) + 1)
      else if (file ~ /^\//) file = ""
      else file = prefix file
    }
    /^DA:/ && file != "" { split(substr($0, 4), da, ","); print file, da[1], da[2] }
    /^end_of_record/ { file = "" }
  ' "$1"
}

{
  lcov_lines "$rust_lcov" ""
  lcov_lines "$ui_lcov" "ui/"
  echo "--diff--"
  changed_lines "$diff"
} | awk -v max_files="$max_files" -v max_ranges="$max_ranges" '
  $0 == "--diff--" { in_diff = 1; next }
  !in_diff {
    key = $1 SUBSEP $2
    # A line listed twice (several records of one file) is covered when any of them ran it.
    if (!(key in hits) || $3 > hits[key]) hits[key] = $3
    next
  }
  {
    key = $1 SUBSEP $2
    if (!(key in hits) || (key in seen)) next
    seen[key] = 1
    total++
    if (hits[key] > 0) { covered++; next }
    if (!($1 in missed)) order[++files] = $1
    missed[$1] = missed[$1] " " $2
  }
  function json(s) { gsub(/\\/, "\\\\", s); gsub(/"/, "\\\"", s); return "\"" s "\"" }
  END {
    printf "{\"covered\":%d,\"total\":%d,\"uncovered\":[", covered, total
    shown = files < max_files ? files : max_files
    for (f = 1; f <= shown; f++) {
      n = split(substr(missed[order[f]], 2), lines, " ")
      # Lines come in diff order, which is ascending within a file; join neighbours into ranges.
      text = ""; ranges = 0; i = 1
      while (i <= n && ranges < max_ranges) {
        j = i
        while (j < n && lines[j + 1] == lines[j] + 1) j++
        text = text (ranges ? ", " : "") lines[i] (j > i ? "-" lines[j] : "")
        ranges++; i = j + 1
      }
      if (i <= n) text = text ", …"
      printf "%s{\"file\":%s,\"lines\":%s}", (f > 1 ? "," : ""), json(order[f]), json(text)
    }
    printf "],\"more_files\":%d}\n", files - shown
  }
' > "$out"
