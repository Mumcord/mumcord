#!/usr/bin/env bash
# Copies the finished bundles into out/ for the workflow artifact the smoke and release jobs use
# (.github/workflows/build-and-smoke.yml). Called by the build job (Linux, and every test build)
# and by the sign job (Windows and macOS releases). Reads from the environment:
#   BUNDLE   space-separated globs of the bundle files, each must match at least one file
#   RELEASE  "true" for a release, anything else for an unsigned test build
#   VERSION, ARCH (macOS releases: name of the updater archive)
#   SHA, SERVER_URL, REPOSITORY, RUN_ID (test builds: the note in UNSIGNED-TEST-BUILD.txt)
#   MUMCORD_MACOS_SIGNED, MUMCORD_WINDOWS_SIGNED ("true" when the sign job signed the bundle)
set -euo pipefail
: "${BUNDLE:?BUNDLE missing}"
mkdir out
# Each word of BUNDLE is one glob. Split first with globbing off, then expand each word. The value
# is not parsed as shell syntax (no $(...), no quotes). Quoting "$BUNDLE" would copy nothing,
# because the packages are selected by those globs.
shopt -s nullglob
# read splits on spaces. It does not glob and does not re-parse the value as shell.
read -r -a bundle_globs <<< "$BUNDLE"
for glob in "${bundle_globs[@]}"; do
  matched=0
  # shellcheck disable=SC2086
  for file in $glob; do
    cp "$file" out/
    matched=1
  done
  if [[ "$matched" -eq 0 ]]; then
    echo "no file matched $glob" >&2
    exit 1
  fi
done
# The in-app updater swaps the whole app from this archive (issue #168); the release job signs
# it. COPYFILE_DISABLE keeps macOS metadata files out of the archive.
if [[ "$RUNNER_OS" == macOS && "$RELEASE" == "true" ]]; then
  COPYFILE_DISABLE=1 tar -czf "out/Mumcord_${VERSION}_${ARCH}.app.tar.gz" \
    -C target/release/bundle/macos Mumcord.app
fi
# Tells the release job to describe the DMG as signed and notarized.
if [[ "${MUMCORD_MACOS_SIGNED:-}" == "true" ]]; then touch out/MACOS-SIGNED; fi
if [[ "${MUMCORD_WINDOWS_SIGNED:-}" == "true" ]]; then touch out/WINDOWS-SIGNED; fi
# Releases carry this note in the release text instead.
if [[ "$RELEASE" == "true" ]]; then ls -l out; exit 0; fi
cat > out/UNSIGNED-TEST-BUILD.txt <<EOF
Mumcord unsigned test build
Commit: $SHA
Workflow run: $SERVER_URL/$REPOSITORY/actions/runs/$RUN_ID

This build is not signed. Windows (SmartScreen) and macOS (Gatekeeper) show a security
warning on first launch. For testing only; not a release.
EOF
ls -l out
