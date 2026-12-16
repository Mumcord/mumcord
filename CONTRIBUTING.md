# Contributing to Mumcord

Thanks for helping. Mumcord is licensed under the AGPL-3.0-only. To keep the option to relicense later (for example for app-store distribution or code signing), every contribution needs a signed-off Contributor License Agreement (CLA).

## Contributor License Agreement

By contributing to Mumcord you agree to the following:

1. You grant the maintainer a perpetual, worldwide, non-exclusive, royalty-free license to use, modify, distribute and relicense your contribution.
2. You confirm that you have the right to contribute it (it is your own work, or you have permission from the owner, including your employer if relevant) and that it does not knowingly infringe anyone else's rights.
3. You keep the copyright to your contribution.
4. Your contribution is also available to everyone under the AGPL-3.0-only, like the rest of Mumcord.

This is a plain summary, not legal advice.

## How to agree

Every pull request must contain this line in its description:

```
I agree to the Mumcord CLA
```

The pull request template already has a checkbox for it. Pull requests without it are not merged.

## Guidelines

- Keep changes small and focused, one logical change per commit.
- Use Conventional Commits (`feat:`, `fix:`, `docs:`, `chore:` ...).
- Build, tests, type checks and linters must pass.
- Never include secrets or connect tests to public Mumble servers; use a local test server.
- Do not bump versions in `package.json` or `Cargo.toml`: the version comes from the release tag at build time, and a local build shows `dev~YYYYMMDD` (see [RELEASING.md](RELEASING.md#versions)).

How the project is run and who decides what is described in [GOVERNANCE.md](GOVERNANCE.md). Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md). Vulnerabilities are reported privately as described in [SECURITY.md](SECURITY.md); what Mumcord protects and why is in [docs/security.md](docs/security.md) and the [assurance case](docs/assurance-case.md).

## Test policy

- **New features come with tests.** New logic gets unit or integration tests in the same pull request: Rust tests next to the code or in the crate's `tests/` folder, UI tests as `*.test.ts(x)` files next to the component (Vitest and Testing Library).
- **Fixed bugs come with a test.** A bug is first reproduced by a test that fails, then fixed; the test stays and keeps the bug from coming back.
- **Critical flows get an end-to-end test.** Connecting, talking, chat and the other flows named in a specification's acceptance criteria are tested end to end in the real app against a local Mumble test server ([`e2e/`](e2e/README.md)). Tests never connect to public or third-party servers.
- **No flaky tests.** Tests do not depend on wall-clock timing or on the network outside the test environment. A flaky test is fixed or removed, not retried until it passes.
- **CI runs everything on every pull request.** The workflows [CI](.github/workflows/ci.yml) (Rust tests on Linux, Windows and macOS, UI tests, linters), [E2E](.github/workflows/e2e.yml) and [Coverage](.github/workflows/coverage.yml) run on every pull request and on `main`. A pull request is merged only when its checks pass.
- Reviewers check that a pull request follows this policy (see [GOVERNANCE.md](GOVERNANCE.md#reviewer)).

## Test coverage

The workflow [Coverage](.github/workflows/coverage.yml) measures line coverage, which both tools count per executable statement, on every pull request and on `main`:

- **Rust:** the workspace tests (`cargo test --workspace`, as in CI) under [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) on Linux. Code that only builds for Windows or macOS is not part of this measurement. Generated code is not counted: the protocol's prost output lives in the separate `mumble-client-protocol` crate.
- **UI:** the Vitest tests with the v8 coverage provider over `ui/src`. The tauri-specta bindings (`ui/src/bindings/`), tests, test helpers and translations are excluded (`vitest.config.ts`).

The job prints a table with each Rust crate, the UI and the combined total to its job summary, with the change against the base branch, and uploads the lcov reports as the artifact `coverage-lcov`. On a pull request, the workflow [Coverage comment](.github/workflows/coverage-comment.yml) posts the same table as one comment and updates it on every push; it also works for pull requests from forks, because the measuring job only reads and the commenting job never runs code from the pull request.

The rules:

- **90 % in total.** The combined line coverage of Rust and UI must be at least 90 %. The job fails when the Rust, UI or combined coverage drops below its floor in [`scripts/ci/coverage-floor.env`](scripts/ci/coverage-floor.env) (a ratchet). The floors are the measured level and move up to the 90 % target as tests are added: raise them in the pull request that raises coverage, and never lower them to let a change pass.
- **New and changed code is covered to at least 90 %.** On a pull request, the job also counts the lines the pull request adds or changes (the diff against its base branch) that the tests measure, and fails when fewer than 90 % of them are covered (`PATCH_FLOOR`, [`scripts/ci/coverage-patch.sh`](scripts/ci/coverage-patch.sh)). Comments, blank lines and files that are not measured do not count. The job summary and the pull request comment show the share and list the uncovered changed lines. Pushes to `main` and milestone branches only check the floors. Tests check results; a test that only runs lines without checking what they do does not count as coverage.
- **Excluding a file is the last resort.** Code that only talks to hardware or the operating system (audio and camera devices, windows, the GPU) is kept thin: the logic is moved out of it into functions that tests can reach. Only a file that is then still untestable may be left out of the measurement, and only in [`scripts/ci/coverage-exclude.txt`](scripts/ci/coverage-exclude.txt), the one list that both the Rust and the UI measurement read, with a comment that says why. The UI's mock backend (`ui/src/api/mock*.ts`), which stands in for the engine in tests, `vite dev` and E2E builds, is listed there as test infrastructure.

To measure locally, install the tool once and run the same script as CI:

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --version 0.9.4 --locked
scripts/ci/coverage.sh
```

The workflow also starts the local test server (`testenv/up.sh v15`, see [testenv/README.md](testenv/README.md); never a public server) and sets `MUMCORD_LIVE=1`, so the app's tests of commands that only work while connected run against a real Mumble server as well as against the in-process fake server. To include them locally, start that server and run `MUMCORD_LIVE=1 scripts/ci/coverage.sh`; without `MUMCORD_LIVE=1` they are skipped with a message, and a plain `cargo test` needs no server.

To check the changed lines of your branch as well, name its base: `COVERAGE_PATCH_BASE=origin/main scripts/ci/coverage.sh` (or the milestone branch). It writes `coverage/rust.lcov`, `coverage/ui/lcov.info` and the table in `coverage/summary.md`. For the UI alone, run `npm run test:coverage`.

Current numbers (line coverage, measured on 16 December 2026 on the branch of #1130 on top of `milestone/0.14.0`; every run of the workflow shows the current ones):

| Part                                    |   Coverage |
| --------------------------------------- | ---------: |
| Rust: `overlay-layer`                   |    100.0 % |
| Rust: `codec`                           |     97.5 % |
| Rust: `store`                           |     97.4 % |
| Rust: `overlay-ipc`                     |     96.5 % |
| Rust: `plugins`                         |     95.6 % |
| Rust: `plugin-sdk`                      |     95.4 % |
| Rust: `speech`                          |     95.4 % |
| Rust: `mumcord-plugin` (tools)          |     95.2 % |
| Rust: `p2p`                             |     94.7 % |
| Rust: `rpc`                             |     94.7 % |
| Rust: `positional`                      |     94.1 % |
| Rust: `engine`                          |     93.9 % |
| Rust: `netsim` (tools)                  |     93.5 % |
| Rust: `effects`                         |     92.3 % |
| Rust: `camera`                          |     91.6 % |
| Rust: `mumble-plugins`                  |     91.1 % |
| Rust: `audio`                           |     87.3 % |
| Rust: `src-tauri` (the app)             |     86.4 % |
| **Rust** (182,474 of 196,883 lines)     | **92.7 %** |
| **UI** (30,649 of 32,412 lines)         | **94.6 %** |
| **Combined** (213,123 of 229,295 lines) | **92.9 %** |

## Performance budgets

The Linux smoke test in [Build and smoke](.github/workflows/build-and-smoke.yml) (run for test builds and releases) checks two performance budgets against the local test server. After the connect, the app stays in the call for a minute of warm-up and then five more minutes without anyone talking. The job fails when a budget is exceeded and prints the measured value next to the budget. The budgets and the length of the idle call live in [`scripts/smoke/budgets.env`](scripts/smoke/budgets.env):

| Budget           | Limit               | What is measured                                                                                                                                                                                                                                                                  |
| ---------------- | ------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Audio processing | p99 under 5 ms      | Time to process one 10 ms frame that 99 % of the frames stay within, the larger of the capture side (DSP and encoding) and the mixer. The engine counts the frames in a fixed histogram of 100 µs buckets and writes the p99 to the log once a minute ("audio processing times"). |
| Memory           | under 5 MB per hour | Growth of the app's resident memory (`VmRSS` of the `mumcord` process; the WebView runs in its own processes), sampled every 5 s and extrapolated to an hour from a straight-line fit.                                                                                            |

The runners have no sound card, so the job starts PipeWire with a silent sink as the default device, whose monitor is the microphone ([`scripts/smoke/start-pipewire.sh`](scripts/smoke/start-pipewire.sh)) and the app runs its real audio path. Both Linux runners (x86_64 and arm64) check the budgets; Windows, macOS and FreeBSD only run the connect check.

Measured on the CI runners on 15 December 2026: audio processing p99 0.3 ms on both Linux runners (capture 0.3 ms, mixer 0.1 ms); memory growth between −2.4 and −0.6 MB per hour over three runs, so the run-to-run noise of the memory figure is about ±2.5 MB per hour. Keep that margin: when a change brings a value close to its budget, fix the cause rather than raise the budget. To run the check locally, pass `--budgets` to `scripts/smoke/smoke.sh` (it needs a throwaway profile, see the script's header).

## Which branch

Bug fixes (and security, crash, CI and dependency fixes) target `main`. New features and enhancements of the current milestone target its branch, `milestone/<version>` (e.g. `milestone/0.8.0`); start your branch from it. See [RELEASING.md](RELEASING.md#branches-milestone-branch-and-main).

## Changelog

Add entries to the `## [Unreleased]` or `## [X.Y.Z] - Unreleased` section of `CHANGELOG.md`. Sections of released versions (a heading with a date) must never change: CI fails a pull request that edits one, and a daily check compares them with the fingerprint in `releases/`. Correct an old entry with a note in the next version instead (see `RELEASING.md`, "Release integrity").

## Raspberry Pi

For memory-conscious ARM64 builds and on-device checks, see [Raspberry Pi development and testing](docs/raspberry-pi.md). The normal Linux/ARM64 client is used; other platforms' build defaults are unchanged.

## Build flags

Cargo features of the app crate (`src-tauri/Cargo.toml`) switch parts of the app that release builds must not have. Release builds (`npm run tauri build`, the release workflow) use none of them.

| Feature        | What it does                                                                               | Who turns it on                        |
| -------------- | ------------------------------------------------------------------------------------------ | -------------------------------------- |
| `test-backend` | Null/WAV-file audio backend chosen by `MUMCORD_AUDIO_BACKEND`, and a throwaway updater key | The E2E build (`e2e/container-run.sh`) |

## Linting workflows and scripts

The CI job "Lint workflows and scripts" runs [actionlint](https://github.com/rhysd/actionlint) over `.github/workflows` and `.github/actions` (it also runs shellcheck on inline `run:` steps) and [shellcheck](https://www.shellcheck.net/) over every `*.sh` file. Run the same checks locally with `scripts/ci/lint-ci.sh`; it needs both tools on your `PATH`, and the CI job pins their versions. If it fails, fix the finding. Where a warning is a false positive, add a `# shellcheck disable=SCxxxx # reason` comment directly above that one command; blanket disables are not accepted.

## Dependency security and licence checks

The CI job "Dependency checks" (`.github/workflows/dependency-audit.yml`) also runs every Monday on `main`, so a new advisory against unchanged dependencies shows up without any pull request. It runs [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) with `deny.toml` for the app workspace and for `scripts/smoke/seed`, and `npm audit --omit=dev --audit-level=high` for the production npm packages. To run it locally: `cargo deny check` in the repository root and in `scripts/smoke/seed`, and the `npm audit` command above.

When it fails:

- **Advisory (security, unsound, unmaintained or yanked crate):** update the crate (`cargo update -p <crate>`). If there is no fix, or the fix needs a major upgrade of something we do not control (for example Tauri), add the advisory id to `ignore` in `deny.toml` with a `reason` and the number of a GitHub issue that tracks it, and mention it in your pull request. Never ignore an advisory without a reason and an issue.
- **Licence:** use a different crate or ask first. The `allow` list in `deny.toml` is the same as `accepted` in `about.toml` (the third-party notices); add a licence to both or to neither.
- **Source:** dependencies come from crates.io only, plus the mumbot tag pinned in `crates/engine/Cargo.toml`. A new git or registry source needs an explicit entry in `[sources]` of `deny.toml` and a reason in the pull request.
- **npm audit:** update the package (`npm update <package>`). If no fixed version exists, say so in the pull request and note the accepted finding here; `npm audit` itself has no ignore list, so the workflow step is adjusted only together with that note. No exceptions are accepted at the moment.

## Chaos tests

The chaos scenarios check that a voice call survives a bad network. Each one runs the engine in a call with a bot on the local test server, puts [`tools/netsim`](tools/netsim/README.md) between the engine and the server, breaks the network in a scripted way and then requires recovery within 30 seconds: connected, back in the right channel, and voice packets sent and received again.

- **Server drops and comes back:** the server is unreachable until the client has failed three reconnect attempts, then it is back. The client must reconnect on its own and rejoin its channel.
- **30 % packet loss** both ways for 15 seconds. The connection must stay up (same session), and voice must work again once the loss stops.
- **Latency spikes** of 100, 300, 500, 150 and 400 ms. Voice must get through both ways during every spike, without a disconnect.

Run all three with one command (it starts `testenv/up.sh v15` if no server answers on its port, and needs `testenv/.env` as described in [testenv/README.md](testenv/README.md)):

```sh
scripts/chaos.sh            # all scenarios
scripts/chaos.sh latency    # only the ones whose name contains "latency"
```

They live in `crates/engine/tests/live_chaos.rs` and take a few minutes, so CI does not run them on pull requests: the workflow "Chaos tests" (`.github/workflows/chaos.yml`) runs them every night and on manual dispatch. Tests only ever use the local test server.

## Fuzzing

`fuzz/` holds [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) targets for the code that reads bytes from servers and other users: `control_frame` (TCP control frames) and `voice_packet` (UDP and tunnelled voice packets in both wire formats), both in the [`mumble-client-protocol`](https://github.com/Mumcord/mumble-client-protocol) crate Mumcord depends on, and `mumcord_hello` (the Mumcord hello plugin data, `crates/engine/src/mumcord.rs`). Each one feeds arbitrary bytes in and fails on a panic, a hang or a stack overflow. The voice decoder is private; cargo-fuzz builds with `--cfg fuzzing`, which exposes `mumble_client_protocol::voice::fuzz_decode` for the target and nothing else.

The fuzz crate is its own workspace because it needs a nightly toolchain and sanitizer flags. It needs `rustup toolchain install nightly`, `cargo install cargo-fuzz` and, for `mumcord_hello`, the same system libraries as the app build. To run a target for a minute:

```sh
cp Cargo.lock fuzz/   # build against the app's dependency versions
cargo +nightly fuzz run voice_packet -- -max_total_time=60
```

A crash saves the input under `fuzz/artifacts/<target>/`; `cargo +nightly fuzz run <target> <file>` reproduces it. Fix the bug with a regular unit test that reproduces it first. The workflow "Fuzzing" (`.github/workflows/fuzz.yml`) runs every target for five minutes each week and on manual dispatch, not on pull requests; when it fails, the crashing input is attached to the run as an artifact.

## Dependency updates

Dependabot (`.github/dependabot.yml`) opens one pull request per ecosystem every Monday for minor and patch updates of Cargo, npm and GitHub Actions dependencies; major updates come as separate pull requests. `tauri-specta` and `specta` are pinned to exact versions and ignored; bump them together by hand.

The third-party notices (`THIRD_PARTY_NOTICES`, `ui/public/third-party-notices.txt`, `ui/public/third-party-notices.json`) are generated automatically: after a dependency change lands on `main`, a workflow opens the pull request "chore: regenerate third-party notices", and every release regenerates them before bundling. Do not update them in your pull request. A new dependency must use an allowed licence (`accepted` in `about.toml` for Rust, `npm_allowed` in `scripts/generate-notices.sh` for npm); see [RELEASING.md](RELEASING.md#third-party-notices).
