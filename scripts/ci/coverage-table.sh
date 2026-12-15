#!/usr/bin/env bash
# Prints the coverage table (Markdown) for the job summary and the pull request comment, from a
# summary written by scripts/ci/coverage-summary.sh, with the change against the base branch when
# its summary is given. When the summary has a patch result (scripts/ci/coverage-patch.sh), a row
# for the changed lines and the list of uncovered ones follow.
#
# Usage: scripts/ci/coverage-table.sh <summary.json> [<base-summary.json>]
#
# The comment workflow (coverage-comment.yml) feeds it the artifact of a pull request run, which a
# pull request from a fork can fill with anything. So the input is validated (crate names and
# whole numbers only, file paths and line ranges for the patch) and the table is built here, never
# copied from the artifact.
set -euo pipefail
# shellcheck source=coverage-floor.env
source "$(dirname "$0")/coverage-floor.env"

current=$1
base=${2:-}
[[ -n "$base" && -f "$base" ]] || base=""

validate='
  def count: type == "number" and . >= 0 and . == floor and . < 1e9;
  def entry: type == "object" and (.covered | count) and (.total | count) and .covered <= .total;
  if type == "object" and (.rust | type == "object")
     and (.rust | to_entries | length < 100 and all(.key | test("^[a-z0-9][a-z0-9_-]{0,63}$")))
     and (.rust | to_entries | all(.value | entry))
     and (.ui | entry)
     and (.patch == null or (.patch | type == "object" and entry and (.more_files | count)
       and (.uncovered | type == "array" and length <= 50 and all(
         type == "object"
         and (.file | type == "string" and test("^[A-Za-z0-9_][A-Za-z0-9_./+-]{0,199}$") and (contains("..") | not))
         and (.lines | type == "string" and test("^[0-9]+(-[0-9]+)?(, [0-9]+(-[0-9]+)?){0,49}(, …)?$"))))))
  then . else error("invalid coverage summary") end'

jq -e "$validate" "$current" > /dev/null
if [[ -n "$base" ]]; then jq -e "$validate" "$base" > /dev/null; fi

# Both summaries go in as one array: [current, base-or-null].
{ jq -c . "$current"; if [[ -n "$base" ]]; then jq -c . "$base"; else echo null; fi; } |
  jq -rs --arg patch_floor "$PATCH_FLOOR" '
  .[0] as $cur | .[1] as $base |
  def pct($e): if $e.total == 0 then null else ($e.covered * 1000 / $e.total | round / 10) end;
  def show($p): if $p == null then "–" else "\($p) %" end;
  def sum($entries): reduce $entries[] as $e ({covered: 0, total: 0};
    {covered: (.covered + $e.covered), total: (.total + $e.total)});
  def parts($s): if $s == null then null else
    ($s.rust | to_entries | map({key: "Rust: \(.key)", value: .value})) as $crates |
    ($crates | from_entries) + {
      "**Rust**": sum([$s.rust[]]),
      "**UI**": $s.ui,
      "**Total**": sum([$s.rust[]] + [$s.ui])
    } end;
  def change($name; $entry; $b):
    if $b == null then "–"
    elif $b[$name] == null then "new"
    else (pct($entry)) as $now | (pct($b[$name])) as $then |
      if $now == null or $then == null then "–"
      else (($now - $then) * 10 | round / 10) as $d |
        if $d > 0 then "+\($d) pp" elif $d < 0 then "\($d) pp" else "±0" end
      end
    end;
  parts($cur) as $now | parts($base) as $then |
  "<!-- mumcord-coverage -->",
  "### Test coverage",
  "",
  "Line coverage of the Rust workspace tests (cargo-llvm-cov, Linux) and the UI tests (Vitest)." +
    (if $base == null then " There is no result from the base branch yet, so nothing is compared." else "" end),
  "",
  "| Part | Covered lines | Coverage | Change |",
  "| --- | ---: | ---: | ---: |",
  ($now | to_entries[] |
    "| \(.key) | \(.value.covered) / \(.value.total) | \(show(pct(.value))) | \(change(.key; .value; $then)) |"),
  ($cur.patch // empty |
    "| **New and changed lines** | \(.covered) / \(.total) | \(show(pct(.)))\(
      if .total > 0 and pct(.) < ($patch_floor | tonumber) then " ❌" else "" end) | – |",
    "",
    "At least \($patch_floor) % of the lines this pull request adds or changes must be covered." +
      (if .total == 0 then " It changes no measured lines." else "" end),
    (if (.uncovered | length) > 0 then
      "",
      "<details><summary>Uncovered changed lines</summary>",
      "",
      (.uncovered[] | "- `\(.file)`: \(.lines)"),
      (if .more_files > 0 then "- and \(.more_files) more files" else empty end),
      "",
      "</details>"
    else empty end))
'
