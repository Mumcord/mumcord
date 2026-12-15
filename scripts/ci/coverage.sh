#!/usr/bin/env bash
# Measures test coverage exactly as the CI workflow "Coverage" does: the Rust workspace tests under
# cargo-llvm-cov and the UI tests under Vitest's v8 coverage. Writes coverage/rust.lcov,
# coverage/ui/lcov.info, coverage/summary.json and coverage/summary.md, then checks the floors.
# Needs cargo-llvm-cov and the llvm-tools-preview component (CONTRIBUTING.md, "Test coverage").
#
# Usage: [COVERAGE_PATCH_BASE=<commit>] scripts/ci/coverage.sh [<base-summary.json>]
#
# With COVERAGE_PATCH_BASE (CI sets it for pull requests), the lines changed since the merge base of
# that commit and the working tree must be covered too (scripts/ci/coverage-patch.sh).
set -euo pipefail
cd "$(dirname "$0")/../.."

rm -rf coverage
mkdir -p coverage

# Files that only talk to hardware or the OS, from the one documented list; vitest.config.ts reads
# the same list for the UI.
ignore_args=()
mapfile -t excluded < <(grep -v -e '^#' -e '^[[:space:]]*$' scripts/ci/coverage-exclude.txt || true)
if (( ${#excluded[@]} > 0 )); then
  regex=$(printf '%s\n' "${excluded[@]}" | sed 's/[][\\.^$*+?(){}|]/\\&/g; s/^/(^|\/)/; s/$/$/' | paste -sd '|')
  ignore_args=(--ignore-filename-regex "$regex")
fi

# The same tests as "Rust tests" in ci.yml. Generated code is not in the workspace: the protocol's
# prost output lives in the mumble-client-protocol crate, and the tauri-specta bindings are
# TypeScript (excluded in vitest.config.ts).
cargo llvm-cov --workspace --locked --lcov --output-path coverage/rust.lcov "${ignore_args[@]}"

# Instrumented code runs slower; a few tests that scan the source tree need more than the default
# five seconds then.
npm run test:coverage

scripts/ci/coverage-summary.sh coverage/rust.lcov coverage/ui/lcov.info coverage/summary.json
if [[ -n "${COVERAGE_PATCH_BASE:-}" ]]; then
  # Fixed prefixes and no renamed-file noise, whatever the local git configuration says.
  git diff --merge-base "$COVERAGE_PATCH_BASE" --unified=0 --no-color --no-ext-diff \
    --src-prefix=a/ --dst-prefix=b/ --find-renames > coverage/patch.diff
  scripts/ci/coverage-patch.sh coverage/rust.lcov coverage/ui/lcov.info coverage/patch.diff coverage/patch.json
  jq --slurpfile patch coverage/patch.json '.patch = $patch[0]' coverage/summary.json > coverage/summary.tmp
  mv coverage/summary.tmp coverage/summary.json
fi
scripts/ci/coverage-table.sh coverage/summary.json "${1:-}" > coverage/summary.md
cat coverage/summary.md
scripts/ci/coverage-check.sh coverage/summary.json
