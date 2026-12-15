#!/usr/bin/env bash
# Downloads FreeBSD packages and everything they depend on into a pkg cache directory, on the Linux
# runner, so that pkg in the FreeBSD VM (PKG_CACHEDIR) finds them there instead of downloading them
# over the VM's slow network:
#   scripts/ci/freebsd-pkg-prefetch.sh <repository-url> <cache-dir> <package> […]
# <repository-url> is the repository pkg in the VM uses, e.g.
# https://pkg.FreeBSD.org/FreeBSD:15:amd64/quarterly. Files already in <cache-dir> with the right
# size are kept. The files get the names pkg gives its cached packages
# (<name>-<version>~<first 10 characters of the checksum>.pkg). pkg checks every cached file against
# the checksum in its own signed catalogue before installing it and downloads it again if it does
# not match, so nothing here has to be trusted. A name the repository does not know is reported and
# skipped; pkg in the VM then fetches what is missing itself.
set -euo pipefail
repo=${1:?repository URL missing}
cache_dir=${2:?cache directory missing}
shift 2
(($# > 0)) || { echo "freebsd-pkg-prefetch.sh: no packages given" >&2; exit 2; }
repo=${repo%/}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

curl -fsSL --retry 3 -o "$work/packagesite.pkg" "$repo/packagesite.pkg"
tar -xf "$work/packagesite.pkg" -C "$work" packagesite.yaml

# The catalogue has one JSON object per line. Prints "<size> <repository path> <cached name>" for
# every package the names need, and "unknown <name>" for a name the catalogue lacks.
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
      | "\(.pkgsize) \(.repopath) \(.name)-\(.version)~\(.sum[0:10])\(.repopath | match("\\.[^./]*$").string)"
    end' "$@" < "$work/packagesite.yaml" > "$work/wanted"

mkdir -p "$cache_dir"
: > "$work/curl.conf"
needed=0 missing=0 bytes=0
while read -r size path name; do
  if [[ $size == unknown ]]; then
    echo "freebsd-pkg-prefetch.sh: $path is not in $repo; pkg in the VM has to find it" >&2
    continue
  fi
  needed=$((needed + 1))
  file=$cache_dir/$name
  if [[ -f $file && $(stat -c %s "$file") == "$size" ]]; then continue; fi
  missing=$((missing + 1))
  bytes=$((bytes + size))
  printf 'url = "%s/%s"\noutput = "%s"\n' "$repo" "$path" "$file" >> "$work/curl.conf"
done < "$work/wanted"

echo "$needed packages needed, $missing to download ($((bytes / 1048576)) MiB)"
# The mirrors answer more than two parallel downloads from one address with 429 Too Many Requests.
if ((missing > 0)); then
  curl -fsS --parallel --parallel-max 2 --retry 5 --config "$work/curl.conf"
fi
