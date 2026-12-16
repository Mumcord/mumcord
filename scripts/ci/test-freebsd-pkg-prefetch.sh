#!/usr/bin/env bash
# Exercises scripts/ci/freebsd-pkg-prefetch.sh against a small fake package repository on disk.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export FREEBSD_PKG_RETRY_PAUSE=0

check() {
  [[ $1 == "$2" ]] || { echo "FAIL: $3: expected '$2', got '$1'" >&2; exit 1; }
}

# pkg's checksums ("2$": BLAKE2b-512 in pkg's base32) of "<name> package\n". The encoding was
# checked against packages and checksums from pkg.FreeBSD.org. The "$" is part of the format.
# shellcheck disable=SC2016
declare -A sums=(
  [app]='2$bt7iz7wbzt697trzfuoj5dw5dj144jqtr1kki7tzb8xditgh6opdy1ju5boefuopnop85immtdbpxneexcz8xey5k5gk9cbg1beykjb'
  [lib]='2$mmdwowmorwgrxqss3furh15mxt5qsa9wroxpf3en68ky9drzdnjr5sq3u7y38ginxwe4dkgexde74fuwrnm8y9td74ic84op6bhqjib'
  [base]='2$ukfgm7c4yr6ujsfrdhyyo56g7mnxy5yako5k8yf5dmpjxk9hqu8r4u8jyqykf7pqkg68wrgghbckw6q74ahtbkip998mizjzna8u5pn'
  [extra]='2$75gr68maznj7dh9jyzjj783855r1yb1x61bbn78rn9srhqab684dissmtcqcfbpfsu8a3e43614axey6uqcjkq9iyofkgtjyheg55jy'
  [bad]='2$g4fujzkyxkjrguyqk83yare6rnyjb4tgy4ioy6sqkqmoawzbb9fzyauxk1qpg8r6aeaokcdsbxcirueu91sz4dc5fauchnznz5xn53n'
)

# app needs lib, lib needs base; extra is not needed. The paths are hashed like the real
# repository's, but the cached names must come from name, version and checksum. The repository's
# copy of bad does not match its checksum.
repo=$work/repo
mkdir -p "$repo/All/Hashed"
add() {
  local name=$1 version=$2 deps=$3 content=${4:-"$1 package"}
  local sum=${sums[$name]}
  local path="All/Hashed/$name-$version~${sum:0:10}.pkg"
  printf '%s\n' "$content" > "$repo/$path"
  jq -nc --arg n "$name" --arg v "$version" --arg s "$sum" --arg p "$path" --argjson d "$deps" \
    --argjson size "$(stat -c %s "$repo/$path")" \
    '{name: $n, version: $v, sum: $s, repopath: $p, path: $p, pkgsize: $size, deps: $d}' \
    >> "$work/packagesite.yaml"
}
add app 1.0 '{"lib": {"origin": "x/lib", "version": "2.1_3"}}'
add lib 2.1_3 '{"base": {"origin": "x/base", "version": "0.9"}}'
add base 0.9 '{}'
add extra 5 '{}'
add bad 1 '{}' 'bad pkgage'
tar -cf "$repo/packagesite.pkg" -C "$work" packagesite.yaml

cache=$work/cache
mkdir -p "$cache"
# A file with the right checksum is kept as it is; one of the right size but with other content is
# downloaded again; a file the package set no longer needs, and pkg's link to it, are removed.
printf 'lib package\n' > "$cache/lib-2.1_3~2\$mmdwowmo.pkg"
touch -d 2000-01-01 "$cache/lib-2.1_3~2\$mmdwowmo.pkg"
printf 'BASE package\n' > "$cache/base-0.9~2\$ukfgm7c4.pkg"
printf 'old\n' > "$cache/lib-2.0~2\$oldoldold.pkg"
ln -s "lib-2.0~2\$oldoldold.pkg" "$cache/lib-2.0.pkg"

output=$(bash "$root/scripts/ci/freebsd-pkg-prefetch.sh" "file://$repo/" "$cache" app nosuch 2> "$work/stderr")
check "${output%%$'\n'*}" "3 packages needed, 2 to download (0 MiB), 2 old files removed" "summary"
check "$(cat "$work/stderr")" \
  "freebsd-pkg-prefetch.sh: nosuch is not in file://$repo; pkg in the VM has to find it" "unknown name"
check "$(find "$cache" -mindepth 1 -printf '%f\n' | sort | tr '\n' ' ')" \
  "app-1.0~2\$bt7iz7wb.pkg base-0.9~2\$ukfgm7c4.pkg lib-2.1_3~2\$mmdwowmo.pkg " "cached files"
check "$(cat "$cache/app-1.0~2\$bt7iz7wb.pkg")" "app package" "downloaded file"
check "$(cat "$cache/base-0.9~2\$ukfgm7c4.pkg")" "base package" "file with the wrong checksum"
check "$(stat -c %Y "$cache/lib-2.1_3~2\$mmdwowmo.pkg")" "$(date -d 2000-01-01 +%s)" "file with the right checksum"

output=$(bash "$root/scripts/ci/freebsd-pkg-prefetch.sh" "file://$repo" "$cache" app)
check "$output" "3 packages needed, 0 to download (0 MiB), 0 old files removed" "second run"

# A download that never matches its checksum is tried three times, then left to pkg in the VM; the
# other packages still arrive, no partial file stays behind, and the script reports the failure.
status=0
output=$(bash "$root/scripts/ci/freebsd-pkg-prefetch.sh" "file://$repo" "$cache" bad extra 2> "$work/stderr") || status=$?
check "$status" 1 "exit status with a bad download"
check "$(grep -c 'checksum does not match' "$work/stderr")" 3 "attempts for a bad download"
check "$(tail -n 2 "$work/stderr" | head -n 1)" \
  "freebsd-pkg-prefetch.sh: bad-1~2\$g4fujzky.pkg: giving up; pkg in the VM has to fetch it" "bad download"
check "$(find "$cache" -mindepth 1 -printf '%f\n' | sort | tr '\n' ' ')" "extra-5~2\$75gr68ma.pkg " "files after a bad download"

echo "freebsd-pkg-prefetch.sh: all checks passed"
