#!/usr/bin/env bash
# Measures test coverage exactly as the CI workflow "Coverage" does: the Rust workspace tests under
# cargo-llvm-cov and the UI tests under Vitest's v8 coverage. Writes coverage/rust.lcov,
# coverage/ui/lcov.info, coverage/summary.json and coverage/summary.md, then checks the ratchet.
# Needs cargo-llvm-cov and the llvm-tools-preview component (CONTRIBUTING.md, "Test coverage").
#
# Usage: scripts/ci/coverage.sh [<base-summary.json>]
set -euo pipefail
cd "$(dirname "$0")/../.."

rm -rf coverage
mkdir -p coverage

# The same tests as "Rust tests" in ci.yml. Generated code is not in the workspace: the protocol's
# prost output lives in the mumble-client-protocol crate, and the tauri-specta bindings are
# TypeScript (excluded in vitest.config.ts).
cargo llvm-cov --workspace --locked --lcov --output-path coverage/rust.lcov

# Instrumented code runs slower; a few tests that scan the source tree need more than the default
# five seconds then.
npm run test:coverage

scripts/ci/coverage-summary.sh coverage/rust.lcov coverage/ui/lcov.info coverage/summary.json
scripts/ci/coverage-table.sh coverage/summary.json "${1:-}" > coverage/summary.md
cat coverage/summary.md
scripts/ci/coverage-check.sh coverage/summary.json
