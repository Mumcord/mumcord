#!/usr/bin/env bash
# Tests scripts/ci/coverage-summary.sh, coverage-table.sh and coverage-check.sh.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
fail() { echo "FAIL: $1" >&2; exit 1; }

cat > "$dir/rust.lcov" <<LCOV
SF:$root/crates/store/src/lib.rs
LF:10
LH:8
end_of_record
SF:$root/crates/store/src/secrets.rs
LF:10
LH:2
end_of_record
SF:$root/src-tauri/src/main.rs
LF:20
LH:5
end_of_record
SF:/home/someone/.cargo/registry/src/foo/lib.rs
LF:100
LH:100
end_of_record
LCOV
cat > "$dir/ui.lcov" <<'LCOV'
SF:src/app/App.tsx
LF:40
LH:30
end_of_record
LCOV

scripts/ci/coverage-summary.sh "$dir/rust.lcov" "$dir/ui.lcov" "$dir/summary.json"
[[ $(jq -c . "$dir/summary.json") == '{"rust":{"src-tauri":{"covered":5,"total":20},"store":{"covered":10,"total":20}},"ui":{"covered":30,"total":40}}' ]] ||
  fail "summary: $(cat "$dir/summary.json")"

table=$(scripts/ci/coverage-table.sh "$dir/summary.json")
grep -qx '<!-- mumcord-coverage -->' <<< "$table" || fail "marker"
grep -qF '| Rust: store | 10 / 20 | 50 % | – |' <<< "$table" || fail "crate row without base"
grep -qF '| **Total** | 45 / 80 | 56.3 % | – |' <<< "$table" || fail "total row"

echo '{"rust":{"store":{"covered":12,"total":20}},"ui":{"covered":30,"total":40}}' > "$dir/base.json"
table=$(scripts/ci/coverage-table.sh "$dir/summary.json" "$dir/base.json")
grep -qF '| Rust: store | 10 / 20 | 50 % | -10 pp |' <<< "$table" || fail "drop against base"
grep -qF '| Rust: src-tauri | 5 / 20 | 25 % | new |' <<< "$table" || fail "new crate"
grep -qF '| **UI** | 30 / 40 | 75 % | ±0 |' <<< "$table" || fail "unchanged"
table=$(scripts/ci/coverage-table.sh "$dir/summary.json" "$dir/missing.json")
grep -qF '| **UI** | 30 / 40 | 75 % | – |' <<< "$table" || fail "missing base file"

# Input from a pull request run is untrusted: anything but crate names and counts is refused.
echo '{"rust":{"<img src=x>":{"covered":1,"total":2}},"ui":{"covered":0,"total":0}}' > "$dir/bad.json"
! scripts/ci/coverage-table.sh "$dir/bad.json" > /dev/null 2>&1 || fail "markup in a crate name"
echo '{"rust":{"store":{"covered":3,"total":2}},"ui":{"covered":0,"total":0}}' > "$dir/bad.json"
! scripts/ci/coverage-table.sh "$dir/bad.json" > /dev/null 2>&1 || fail "covered above total"

printf 'RUST_FLOOR=35\nUI_FLOOR=75\nTOTAL_FLOOR=56\n' > "$dir/floor.env"
scripts/ci/coverage-check.sh "$dir/summary.json" "$dir/floor.env" > /dev/null || fail "at the floors"
printf 'RUST_FLOOR=40\nUI_FLOOR=75\nTOTAL_FLOOR=56\n' > "$dir/floor.env"
! scripts/ci/coverage-check.sh "$dir/summary.json" "$dir/floor.env" > /dev/null 2>&1 || fail "below the Rust floor"

echo "coverage scripts: ok"
