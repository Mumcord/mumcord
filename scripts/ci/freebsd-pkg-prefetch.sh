#!/usr/bin/env bash
# Downloads FreeBSD packages and everything they depend on into a pkg cache directory, on the Linux
# runner, so that pkg in the FreeBSD VM (PKG_CACHEDIR) finds them there instead of downloading them
# over the VM's slow network:
#   scripts/ci/freebsd-pkg-prefetch.sh <repository-url> <cache-dir> <package> […]
# <repository-url> is the repository pkg in the VM uses, e.g.
# https://pkg.FreeBSD.org/FreeBSD:15:amd64/latest. The files get the names pkg gives its cached
# packages (<name>-<version>~<first 10 characters of the checksum>.pkg).
#
# Files already in <cache-dir> whose checksum matches the catalogue are kept, so a cache restored
# from an older package set only needs the packages that changed; files the package set no longer
# needs are deleted, so the cache does not grow from week to week. The rest is downloaded
# FREEBSD_PKG_JOBS (default 8) at a time, each file with its own timeouts and up to four attempts
# (pausing FREEBSD_PKG_RETRY_PAUSE seconds, default 5, times the attempt in between), and checked
# against the catalogue's checksum before it is put in place.
#
# pkg.FreeBSD.org answers many downloads from one address, such as a GitHub runner's shared one,
# with 429 Too Many Requests. Like pkg itself, the downloads therefore also go to the project's
# mirrors, which the SRV record _https._tcp.pkg.all.FreeBSD.org lists: the fastest of them share the
# files, and a file moves on to the next one when an attempt fails. The connection still names pkg.FreeBSD.org, whose
# certificate the mirrors present. Another repository host, or no mirror found, downloads from the
# repository URL itself. pkg in the VM checks every cached file
# against its own signed catalogue again before installing it, so nothing here has to be trusted. A
# name the repository does not know, or a file that cannot be downloaded, is reported and skipped;
# pkg in the VM then fetches what is missing itself.
set -euo pipefail

# pkg's checksum of a file in the "2$" format: BLAKE2b-512 of the file, encoded with pkg's own base32
# (pkg_checksum_encode_base32 in libpkg: its alphabet, least significant bits first).
pkg_sum() {
  local hex alphabet=ybndrfg8ejkmcpqxot1uwisza345h769 out='2$' acc=0 bits=0 i
  hex=$(b2sum -l 512 "$1")
  hex=${hex%% *}
  for ((i = 0; i < ${#hex}; i += 2)); do
    acc=$((acc | 16#${hex:i:2} << bits))
    bits=$((bits + 8))
    while ((bits >= 5)); do
      out+=${alphabet:acc & 31:1}
      acc=$((acc >> 5))
      bits=$((bits - 5))
    done
  done
  if ((bits > 0)); then out+=${alphabet:acc:1}; fi
  printf '%s\n' "$out"
}

# Downloads <url> to <file> and checks it against <sum>; <index> picks the first mirror. A failed or
# stalled transfer or a wrong checksum is tried again at the next mirror after a pause. The file
# only appears under its name once it is complete.
fetch() {
  local url=$1 file=$2 sum=$3 index=$4 attempt host
  local -a mirrors route
  read -ra mirrors <<< "${PREFETCH_MIRRORS-}"
  host=${url#*://}
  host=${host%%/*}
  for attempt in 1 2 3 4; do
    route=()
    if ((${#mirrors[@]} > 0)); then
      route=(--connect-to "$host::${mirrors[(index + attempt) % ${#mirrors[@]}]}:")
    fi
    if curl -fsS --connect-timeout 20 --speed-limit 102400 --speed-time 30 --max-time 900 \
      "${route[@]}" -o "$file.part" "$url"; then
      if [[ $(pkg_sum "$file.part") == "$sum" ]]; then
        mv "$file.part" "$file"
        return 0
      fi
      echo "freebsd-pkg-prefetch.sh: ${url##*/}: checksum does not match (attempt $attempt)" >&2
    else
      echo "freebsd-pkg-prefetch.sh: ${url##*/}: download failed (attempt $attempt)" >&2
    fi
    rm -f "$file.part"
    if ((attempt < 4)); then sleep $((attempt * ${FREEBSD_PKG_RETRY_PAUSE:-5})); fi
  done
  echo "freebsd-pkg-prefetch.sh: ${url##*/}: giving up; pkg in the VM has to fetch it" >&2
  return 1
}

# xargs runs the downloads through this script again, one file per call.
if [[ ${1-} == --fetch ]]; then
  shift
  fetch "$@"
  exit
fi

repo=${1:?repository URL missing}
cache_dir=${2:?cache directory missing}
shift 2
(($# > 0)) || { echo "freebsd-pkg-prefetch.sh: no packages given" >&2; exit 2; }
repo=${repo%/}
jobs=${FREEBSD_PKG_JOBS:-8}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Each candidate, pkg.FreeBSD.org included, downloads the catalogue for up to 10 seconds at once;
# the fastest, and those at least a quarter as fast, take the downloads. Far-away mirrors are slow.
PREFETCH_MIRRORS=
if [[ ${repo,,} == https://pkg.freebsd.org/* ]] && command -v dig > /dev/null; then
  host=${repo#*://}
  host=${host%%/*}
  : > "$work/speeds"
  for mirror in "$host" $(dig +short SRV _https._tcp.pkg.all.FreeBSD.org | awk '{sub(/\.$/, "", $4); print $4}'); do
    {
      speed=$(curl -fsS -o /dev/null --connect-timeout 5 --max-time 10 -w '%{speed_download}' \
        --connect-to "$host::$mirror:" "$repo/packagesite.pkg" 2> /dev/null) || [[ $? == 28 ]] || speed=0
      speed=${speed:-0}
      echo "${speed%.*} $mirror" >> "$work/speeds"
    } &
  done
  wait
  PREFETCH_MIRRORS=$(sort -rn "$work/speeds" | awk 'NR == 1 { best = $1 } $1 > 0 && $1 * 4 >= best { print $2 }' | tr '\n' ' ')
fi
export PREFETCH_MIRRORS

curl -fsSL --connect-timeout 20 --max-time 300 --retry 4 --retry-all-errors \
  -o "$work/packagesite.pkg" "$repo/packagesite.pkg"
tar -xf "$work/packagesite.pkg" -C "$work" packagesite.yaml

# The catalogue has one JSON object per line. Prints "<size> <repository path> <cached name> <sum>"
# for every package the names need, and "unknown <name>" for a name the catalogue lacks.
jq -rn --args '
  (reduce inputs as $p ({}; .[$p.name] = $p)) as $db
  | {todo: $ARGS.positional, seen: {}}
  | until(.todo == [];
      .todo[0] as $name
      | .todo |= .[1:]
      | if .seen[$name] != null then .
        elif $db[$name] == null then .seen[$name] = false
        else .seen[$name] = true | .todo += ($db[$name].deps // {} | keys)
        end)
  | .seen | to_entries[]
  | if .value | not then "unknown \(.key)"
    else $db[.key]
      | "\(.pkgsize) \(.repopath) \(.name)-\(.version)~\(.sum[0:10])\(.repopath | match("\\.[^./]*$").string) \(.sum)"
    end' "$@" < "$work/packagesite.yaml" > "$work/wanted"

mkdir -p "$cache_dir"
: > "$work/keep"
: > "$work/todo"
needed=0 missing=0 bytes=0
while read -r size path name sum; do
  if [[ $size == unknown ]]; then
    echo "freebsd-pkg-prefetch.sh: $path is not in $repo; pkg in the VM has to find it" >&2
    continue
  fi
  needed=$((needed + 1))
  printf '%s\n' "$name" >> "$work/keep"
  file=$cache_dir/$name
  if [[ -f $file && $(stat -c %s "$file") == "$size" && $(pkg_sum "$file") == "$sum" ]]; then
    continue
  fi
  missing=$((missing + 1))
  bytes=$((bytes + size))
  printf '%s\n' "$repo/$path" "$file" "$sum" "$missing" >> "$work/todo"
done < "$work/wanted"

# Everything else in the cache: packages of an older set, pkg's links to them, broken downloads.
removed=0
while IFS= read -r -d '' file; do
  if ! grep -qxF "${file##*/}" "$work/keep"; then
    rm -f "$file"
    removed=$((removed + 1))
  fi
done < <(find "$cache_dir" -mindepth 1 -maxdepth 1 \( -type f -o -type l \) -print0)

echo "$needed packages needed, $missing to download ($((bytes / 1048576)) MiB), $removed old files removed"
if [[ -n $PREFETCH_MIRRORS ]]; then echo "Mirrors: $PREFETCH_MIRRORS"; fi
if ((missing > 0)); then
  start=$SECONDS
  # One failed file must not stop the others: xargs keeps going and reports the failure at the end.
  if xargs -d '\n' -n 4 -P "$jobs" bash "$0" --fetch < "$work/todo"; then
    echo "Downloaded in $((SECONDS - start)) s"
  else
    echo "freebsd-pkg-prefetch.sh: some packages could not be downloaded ($((SECONDS - start)) s)" >&2
    exit 1
  fi
fi
