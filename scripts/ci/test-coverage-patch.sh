#!/usr/bin/env bash
# Tests scripts/ci/coverage-patch.sh and the patch parts of coverage-table.sh and coverage-check.sh.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
fail() { echo "FAIL: $1" >&2; exit 1; }

# lib.rs: lines 10-14 executable, 12 and 13 not run. new.rs: 1-3, none run. main.tsx: 5 run, 6 not.
cat > "$dir/rust.lcov" <<LCOV
SF:$root/crates/store/src/lib.rs
DA:10,4
DA:11,1
DA:12,0
DA:13,0
DA:14,2
end_of_record
SF:$root/crates/store/src/new.rs
DA:1,0
DA:2,0
DA:3,0
end_of_record
SF:/home/someone/.cargo/registry/src/foo/lib.rs
DA:1,0
end_of_record
LCOV
cat > "$dir/ui.lcov" <<'LCOV'
SF:src/app/App.tsx
DA:5,3
DA:6,0
end_of_record
LCOV

# Changed: lib.rs 9-13 (9 is a comment) and a deletion-only hunk; new.rs 1-4 (4 is blank); App.tsx
# 5-6; a README and a deleted file that are not measured.
cat > "$dir/patch.diff" <<'DIFF'
diff --git a/crates/store/src/lib.rs b/crates/store/src/lib.rs
--- a/crates/store/src/lib.rs
+++ b/crates/store/src/lib.rs
@@ -9,4 +9,5 @@ fn a() {
+// comment
+x();
+y();
+z();
+w();
@@ -40,2 +41,0 @@ fn b() {
-gone();
-gone();
diff --git a/crates/store/src/new.rs b/crates/store/src/new.rs
new file mode 100644
--- /dev/null
+++ b/crates/store/src/new.rs
@@ -0,0 +1,4 @@
+fn n() {
+    n();
+}
+
diff --git a/ui/src/app/App.tsx b/ui/src/app/App.tsx
--- a/ui/src/app/App.tsx
+++ b/ui/src/app/App.tsx
@@ -5 +5 @@ export function App() {
+  render();
@@ -6 +6 @@ export function App() {
+  other();
diff --git a/README.md b/README.md
--- a/README.md
+++ b/README.md
@@ -1 +1 @@
+# Mumcord
diff --git a/crates/store/src/old.rs b/crates/store/src/old.rs
deleted file mode 100644
--- a/crates/store/src/old.rs
+++ /dev/null
@@ -1,2 +0,0 @@
-fn old() {
-}
DIFF

scripts/ci/coverage-patch.sh "$dir/rust.lcov" "$dir/ui.lcov" "$dir/patch.diff" "$dir/patch.json"
expected='{"covered":3,"total":9,"uncovered":[{"file":"crates/store/src/lib.rs","lines":"12-13"},{"file":"crates/store/src/new.rs","lines":"1-3"},{"file":"ui/src/app/App.tsx","lines":"6"}],"more_files":0}'
[[ $(jq -c . "$dir/patch.json") == "$expected" ]] || fail "patch: $(cat "$dir/patch.json")"

# The list is capped, so the pull request comment stays short.
COVERAGE_PATCH_MAX_FILES=1 COVERAGE_PATCH_MAX_RANGES=1 \
  scripts/ci/coverage-patch.sh "$dir/rust.lcov" "$dir/ui.lcov" "$dir/patch.diff" "$dir/capped.json"
[[ $(jq -c '[.uncovered, .more_files]' "$dir/capped.json") == '[[{"file":"crates/store/src/lib.rs","lines":"12-13"}],2]' ]] ||
  fail "cap: $(cat "$dir/capped.json")"
printf '+++ b/crates/store/src/lib.rs\n@@ -1,0 +10,5 @@\n' > "$dir/gaps.diff"
sed -i 's/^DA:11,1$/DA:11,0/; s/^DA:12,0$/DA:12,5/' "$dir/rust.lcov"
COVERAGE_PATCH_MAX_RANGES=1 scripts/ci/coverage-patch.sh "$dir/rust.lcov" "$dir/ui.lcov" "$dir/gaps.diff" "$dir/gaps.json"
[[ $(jq -r '.uncovered[0].lines' "$dir/gaps.json") == '11, …' ]] || fail "range cap: $(cat "$dir/gaps.json")"

# A change without measured lines has nothing to cover.
printf '+++ b/README.md\n@@ -1 +1 @@\n' > "$dir/docs.diff"
scripts/ci/coverage-patch.sh "$dir/rust.lcov" "$dir/ui.lcov" "$dir/docs.diff" "$dir/docs.json"
[[ $(jq -c . "$dir/docs.json") == '{"covered":0,"total":0,"uncovered":[],"more_files":0}' ]] || fail "docs only"

echo '{"rust":{"store":{"covered":9,"total":10}},"ui":{"covered":9,"total":10}}' > "$dir/summary.json"
with_patch() { jq --slurpfile p "$1" '.patch = $p[0]' "$dir/summary.json" > "$2"; }
with_patch "$dir/patch.json" "$dir/low.json"
table=$(scripts/ci/coverage-table.sh "$dir/low.json")
grep -qF '| **New and changed lines** | 3 / 9 | 33.3 % ❌ | – |' <<< "$table" || fail "patch row"
# shellcheck disable=SC2016 # literal backticks of Markdown code
grep -qF -- '- `crates/store/src/new.rs`: 1-3' <<< "$table" || fail "uncovered list"
table=$(scripts/ci/coverage-table.sh "$dir/summary.json")
! grep -q 'New and changed' <<< "$table" || fail "patch row without a patch result"

printf 'RUST_FLOOR=90\nUI_FLOOR=90\nTOTAL_FLOOR=90\nPATCH_FLOOR=90\n' > "$dir/floor.env"
scripts/ci/coverage-check.sh "$dir/summary.json" "$dir/floor.env" > /dev/null || fail "no patch result"
! scripts/ci/coverage-check.sh "$dir/low.json" "$dir/floor.env" > /dev/null 2>&1 || fail "below the patch floor"
with_patch "$dir/docs.json" "$dir/docs-summary.json"
scripts/ci/coverage-check.sh "$dir/docs-summary.json" "$dir/floor.env" > /dev/null || fail "no measured lines changed"
echo '{"covered":9,"total":10,"uncovered":[],"more_files":0}' > "$dir/high.json"
with_patch "$dir/high.json" "$dir/high-summary.json"
scripts/ci/coverage-check.sh "$dir/high-summary.json" "$dir/floor.env" > /dev/null || fail "at the patch floor"

# Input from a pull request run is untrusted: only plain paths and line ranges are accepted.
# shellcheck disable=SC2016 # literal backticks in a hostile path
for bad in '{"file":"a/`b`.rs","lines":"1"}' '{"file":"../x.rs","lines":"1"}' '{"file":"a.rs","lines":"1 <img>"}'; do
  echo "{\"covered\":0,\"total\":1,\"uncovered\":[$bad],\"more_files\":0}" > "$dir/bad.json"
  with_patch "$dir/bad.json" "$dir/bad-summary.json"
  ! scripts/ci/coverage-table.sh "$dir/bad-summary.json" > /dev/null 2>&1 || fail "accepted $bad"
done

echo "coverage patch script: ok"
