#!/usr/bin/env bash
# Exercises scripts/ci/freebsd-pkg-prefetch.sh against a small fake package repository on disk.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

check() {
  [[ $1 == "$2" ]] || { echo "FAIL: $3: expected '$2', got '$1'" >&2; exit 1; }
}

# app needs lib, lib needs base; extra is not needed. The paths are hashed like the real
# repository's, but the cached names must come from name, version and checksum.
repo=$work/repo
mkdir -p "$repo/All/Hashed"
add() {
  local name=$1 version=$2 sum=$3 deps=$4
  local path="All/Hashed/$name-$version~${sum:0:10}.pkg"
  printf '%s package\n' "$name" > "$repo/$path"
  jq -nc --arg n "$name" --arg v "$version" --arg s "$sum" --arg p "$path" --argjson d "$deps" \
    --argjson size "$(stat -c %s "$repo/$path")" \
    '{name: $n, version: $v, sum: $s, repopath: $p, path: $p, pkgsize: $size, deps: $d}' \
    >> "$work/packagesite.yaml"
}
add app 1.0 "2\$aaaaaaaaaaaaaaaa" '{"lib": {"origin": "x/lib", "version": "2.1_3"}}'
add lib 2.1_3 "2\$bbbbbbbbbbbbbbbb" '{"base": {"origin": "x/base", "version": "0.9"}}'
add base 0.9 "2\$cccccccccccccccc" '{}'
add extra 5 "2\$dddddddddddddddd" '{}'
tar -cf "$repo/packagesite.pkg" -C "$work" packagesite.yaml

cache=$work/cache
mkdir -p "$cache"
# A file of the right size is kept as it is; one of the wrong size is downloaded again.
printf 'old package\n' > "$cache/lib-2.1_3~2\$bbbbbbbb.pkg"
printf 'short\n' > "$cache/base-0.9~2\$cccccccc.pkg"

output=$(bash "$root/scripts/ci/freebsd-pkg-prefetch.sh" "file://$repo/" "$cache" app nosuch 2> "$work/stderr")
check "$output" "3 packages needed, 2 to download (0 MiB)" "summary"
check "$(cat "$work/stderr")" \
  "freebsd-pkg-prefetch.sh: nosuch is not in file://$repo; pkg in the VM has to find it" "unknown name"
check "$(find "$cache" -type f -printf '%f\n' | sort | tr '\n' ' ')" \
  "app-1.0~2\$aaaaaaaa.pkg base-0.9~2\$cccccccc.pkg lib-2.1_3~2\$bbbbbbbb.pkg " "cached files"
check "$(cat "$cache/app-1.0~2\$aaaaaaaa.pkg")" "app package" "downloaded file"
check "$(cat "$cache/base-0.9~2\$cccccccc.pkg")" "base package" "file of the wrong size"
check "$(cat "$cache/lib-2.1_3~2\$bbbbbbbb.pkg")" "old package" "file of the right size"

output=$(bash "$root/scripts/ci/freebsd-pkg-prefetch.sh" "file://$repo" "$cache" app)
check "$output" "3 packages needed, 0 to download (0 MiB)" "second run"

echo "freebsd-pkg-prefetch.sh: all checks passed"
