# Mumcord – modern Mumble client

Mumcord is a modern voice chat client that speaks the Mumble protocol and stays compatible with standard Mumble servers (murmur / mumble-server). Overview: `specs/roadmap.md`. Each epic gets `specs/{nr}-{name}-specification.md`; specs are created with the `/spec` skill and built with `/dev`.
The user is a product manager and not a technical person → make technology decisions with a clear recommendation, explained simply.
Everything is in English: chat, specs, docs, code, comments, commit messages and UI text.

## Answer style: caveman mode (always)

- Chat answers extremely short: no filler, no intro, no repetition. Sentence fragments are fine.
- Only the result and next steps. Bullet points instead of prose. For code changes, `file:line` is enough instead of code excerpts.
- Must still be understandable for a non-technical person.
- **Applies to chat only.** Specs, brainstorming files, docs, commit messages and code comments are written fully and cleanly.

## Way of working

- Specs are the truth: only build what the specification says. Unclear or contradictory → ask instead of guessing. No scope creep.
- Delete your own build cache in ~/.cache/mumcord-build/<agent> when done (Rust targets are 10–20 GB each).
- One task = small, verifiable steps. Every epic must be verifiable in the running client against a local test server (acceptance criteria of the spec).
- One fresh agent per subtask with a self-contained brief. Never bundle several tasks into one agent. The agent ends after its final report; follow-up work gets a new agent.
- Commit only on request (exception: `/spec` commits the finished spec). Never `git add -A`. Never push without being asked.
- Before every push, rebase the branch onto the latest state of its base branch (`main` or the milestone branch, see "Branches and releases") instead of merging the base into it. On an already pushed feature branch, push with `--force-with-lease`; never force-push `main` or a milestone branch.
- Commits are small and focused: one logical change per commit, Conventional Commits style (`feat:`, `fix:`, `docs:`, `chore:` …), clear English message. Never add AI attribution: no `Co-Authored-By` trailers, no "Generated with" lines, no mention of Claude or AI.
- **Thanks in the changelog:** whenever code or an idea comes from someone outside the team (a pull request, an issue, a feature request, a bug report, a translation), the `CHANGELOG.md` entry for it ends with a thanks sentence that names them, in the style of the existing entries: "Thanks to @user for the idea (#123)" or "Thanks to @user for the fix (#123)". The team is the organization's members; when unsure whether someone is on the team, thank them.
- **Security updates in the changelog:** every security fix gets an entry under "Security" in `CHANGELOG.md`, also when it is only a dependency update. It names the package and version, the advisory (RUSTSEC, GHSA or CVE), what could go wrong in plain words, and whether Mumcord users are affected. Problems that only touch build or test tools are listed too and say so.
- Secrets never go into the repo (no passwords, signing keys or private certificates in files, docs or examples). Use only local env files that are git-ignored and CI variables.
- Never connect to public or third-party Mumble servers for testing; use a local test server.
- **Client only.** Never build, require or modify anything on the server side (no server plugins or server config changes). Optional companion services (e.g. a relay or a bot) are allowed, but only in their own repos, and Mumcord must work fully without them against an unmodified standard Mumble server. Nothing may ever be required on the server side.

## Branches and releases

- **Milestone branch:** every milestone (e.g. 0.8.0) has one branch `milestone/<version>` (e.g. `milestone/0.8.0`), created from `main` when the milestone starts. Every feature and enhancement of that milestone goes there: feature branches start from it and their pull requests target it.
- **Fixes go to `main`:** bug fixes, security fixes, crash fixes, CI, dependency updates and docs that apply to the released app target `main` directly. They ship as patch releases (`X.Y.Z+1`) tagged on `main`.
- **Keep the milestone branch current:** after something lands on `main`, merge `main` into the milestone branch with a pull request "chore: sync main into milestone/<version>" (a merge, never a rebase, because the branch is shared). Resolve `CHANGELOG.md` conflicts by keeping both sides.
- **Milestone release:** when the milestone is done, a pull request merges `milestone/<version>` into `main`. Once it is merged and CI/E2E are green, the release is tagged on `main` as described in `RELEASING.md`. Afterwards the milestone branch is deleted and the next one is created from `main`.
- **Choosing the base:** an issue labelled `bug` (or a security or crash fix) → `main`. Anything else in a milestone (`enhancement`, new spec work) → the milestone branch. If unsure, ask. Each pull request names its base in the description.
- Tags and releases only ever come from `main`; nothing is released from a milestone branch.

## Stack

- **Core & backend:** Rust (edition 2024, MSRV 1.97) as a Cargo workspace of crates: `protocol` (Mumble wire protocol, protobuf via prost), `engine` (sessions, chat, state), `audio` and `codec` (devices, Opus, jitter buffer, mixing, DSP), `store` (SQLite via rusqlite, secrets via keyring), `p2p` (QUIC via quinn), `camera`, `effects`, `positional` (Mumble Link), `plugins` and `plugin-sdk` (Wasm plugin host and SDK), `overlay-ipc` and `overlay-layer` (in-game overlay content and Mumcord's layer library). Video encoding and decoding (VP9, AV1, hardware encoders) come from the public crate `hwcodec`. Camera background effects (person segmentation, blur, background images) come from the public crate `bgmatte`; `effects` keeps only the Mumcord side (effects thread, settings, locating ONNX Runtime). The Linux in-game overlay's Vulkan layer, OpenGL hook and IPC channel come from the public crate `ingame-overlay`; `overlay-ipc` and `overlay-layer` keep what Mumcord shows.
- **UI:** Tauri 2 + React 19 + TypeScript in the platform WebView (WebKitGTK on Linux, WebView2 on Windows, WKWebView on macOS). Bindings generated by tauri-specta; UI never talks to the network directly.
- **Networking:** tokio async runtime; TLS via rustls + aws-lc-rs (OS certificate store through rustls-platform-verifier); QUIC via quinn for client-to-client connections; HTTP via reqwest.
- **Audio:** cpal for devices (ALSA/PipeWire/CoreAudio/WASAPI); Opus codec; noise suppression (rnnoise, nnnoiseless); echo cancellation and AGC (sonora); resampling (rubato).
- **Plugins:** WebAssembly components in wasmtime without WASI; `.mcplugin` zip packages; repository and package signatures via minisign.
- **Target platforms:** Linux (AppImage, deb, rpm, AUR), Windows (MSI, portable), macOS (dmg, app). Android and iOS are planned for Epic 5.
- **Packaging & release:** Tauri updater, code signing on every platform, SBOM and third-party notices generated per release.

## Coding rules

**General**
- Simple over clever. No speculative abstractions. No dead code, no commented-out blocks.
- Comments explain the *why*, not the *what*.
- Follow the style of the surrounding code.
- Never swallow errors silently: log them or report them cleanly to the user.
- Strict typing wherever the language allows it; no escape hatches (`any`, unchecked casts) without a reason.

**Real-time audio & networking**
- Never block the audio thread (no allocation, locks, I/O or logging in the real-time path).
- Keep protocol handling, audio pipeline and UI in separate modules; UI never talks to the network directly.
- Stay compatible with standard Mumble servers; no private protocol extensions.

**UI**
- If the issue has a mockup, follow it as closely as possible; deviations need a reason stated in the PR.
- Every UI change needs dark and light screenshots: committed to `docs/images/screenshots/` and embedded in the PR description.
- Keep components small. Separate state/data access from presentation.
- Accessibility: keyboard operable, screen-reader labels, respects system theme and scaling.

**Tests**
- New logic gets tests. Critical flows get an integration test along the acceptance criteria, against a local test server.
- A bug is first reproduced with a test, then fixed.
- New and changed code is covered to at least 90 % (CI checks it); total coverage must stay at least 90 %. Untestable hardware/OS code is kept thin and excluded only in `scripts/ci/coverage-exclude.txt`, with a reason (CONTRIBUTING.md, "Test coverage").
- Before "done": build, tests, type checks and linters pass. If not, say so honestly.

**Security & privacy**
- TLS always on; verify server certificates and warn clearly on changes. Protect the user's client certificate (it is their identity).
- No personal data, chat contents or audio in logs.
- Treat everything from the server (names, comments, chat HTML) as untrusted input: sanitize before rendering.
