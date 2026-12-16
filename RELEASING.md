# Releasing Mumcord

Releases are built by GitHub Actions (`.github/workflows/release.yml`). Pushing a version tag such as `v0.1.0` that points to a commit on `main` builds the Windows installer (`.exe`), the macOS disk images (`.dmg`, one for Apple Silicon and one for Intel, each built and smoke-tested on a runner of its architecture) and the Linux AppImage, smoke-tests each one against a local Mumble server, and creates a **draft** GitHub Release with the files and a `SHA256SUMS` checksum file. Nothing becomes public until you publish the draft.

Builds are unsigned until code signing is set up (Windows via a Certum code signing certificate in SimplySign, macOS via an Apple Developer ID: see [docs/release-signing.md](docs/release-signing.md) and the [code signing policy](CODE_SIGNING.md)). The release notes say per platform whether the build is signed and explain the SmartScreen and Gatekeeper warnings for unsigned ones.

## Branches: milestone branch and `main`

- Feature work for a milestone (e.g. 0.8.0) collects on `milestone/0.8.0`, a branch created from `main` when the milestone starts. Feature pull requests target that branch.
- Bug fixes, security and crash fixes, CI and dependency updates target `main` and ship as patch releases (`0.7.2`, `0.7.3`, …) tagged on `main`.
- After a fix lands on `main`, `main` is merged into the milestone branch (pull request "chore: sync main into milestone/0.8.0"; a merge, not a rebase).
- Releasing the milestone: merge `milestone/0.8.0` into `main` with a pull request, wait for green CI/E2E on `main`, then tag `v0.8.0` on `main` as below. Delete the milestone branch and create the next one from `main`.
- Milestone branches are protected like `main` (ruleset "Protect main": no deletion, no force-push, changes only through pull requests). To delete a released milestone branch, an organisation owner removes `refs/heads/milestone/*` from the ruleset's branches for a moment, deletes the branch and adds the pattern back. Check before deleting that the branch has nothing `main` lacks (`git log origin/main..origin/milestone/0.8.0` shows only merge commits).
- Every release tag points to a commit on `main` (the Release workflow checks it). The only tags on a milestone branch are release candidates (`v0.8.0-rc.1`), which become GitHub pre-releases for testing, never final releases (see [Release candidates](#release-candidates)).

## Versions

The version is set at build time from git; nobody bumps it in the manifests by hand.

| Build                                | Version shown in the app (About, diagnostics, log, server) | Package version of the bundles                |
| ------------------------------------ | ---------------------------------------------------------- | --------------------------------------------- |
| Release tag `vX.Y.Z` (`release.yml`) | `X.Y.Z`                                                    | `X.Y.Z`                                       |
| Release candidate `vX.Y.Z-rc.N`      | `X.Y.Z-rc.N`                                               | see [Release candidates](#release-candidates) |
| CI build of `main` or a pull request | `dev~<short commit>`, e.g. `dev~a1b2c3d`                   | test builds: the latest `v*` tag              |
| Local build                          | `dev~YYYYMMDD`, plus `-dirty` with uncommitted changes     | the version in `Cargo.toml`                   |

- **Display version.** `src-tauri/build.rs` reads `MUMCORD_VERSION` (set by CI: the tag's version in releases, `dev~<short commit>` in `ci.yml`, `e2e.yml` and test builds). Without it, it uses the build date and asks git whether the tree has uncommitted changes; without git (for example a source tarball) it leaves out `-dirty` instead of failing. The rules are in `src-tauri/build/version.rs`. Dev builds never look for updates, since they are newer than the release they are based on. Theme share codes keep the numeric package version, because other clients reject a version they cannot parse.
- **Package version.** Installer formats need a plain number (RPM rejects `-`, MSI/NSIS want `X.Y.Z`, macOS bundle versions are numeric), so dev bundles carry the version of the latest `v*` tag (`scripts/latest-release-version.sh`) and only the app's display version says `dev~…`.
- **Setting it.** `scripts/set-version.sh X.Y.Z` writes the version into `package.json`, `package-lock.json`, `[workspace.package]` in `Cargo.toml` (every crate inherits it), the requirements of the internal crates crates.io needs (`version = "X.Y"`), `Cargo.lock` and `scripts/smoke/seed/Cargo.lock`. CI runs it on a fresh checkout and never commits the result; `scripts/ci/test-set-version.sh` checks it on every CI run. `src-tauri/tauri.conf.json` has no version on purpose: Tauri takes the app version from `Cargo.toml`. Do not add one.

Between a release and the merge of its sync pull request (step 4), the manifests in the repository keep the version of an older release; that is expected. Dev builds are not affected: their display version comes from git and their package version from the latest `v*` tag, never from the manifests.

## 1. Check the changelog

No release pull request is needed. Make sure `CHANGELOG.md` on `main` has a section for the version, headed `## [0.4.3] - Unreleased` (a plain `## [Unreleased]` section works too: it is renamed after the release). Its text becomes the "What's new" part of the release notes, so write it for users. Do not put a date in the heading; the sync pull request (step 4) adds the tag's date.

Work through the manual checks of the release, for 0.9.0 [docs/manual-checklist-0.9.0.md](docs/manual-checklist-0.9.0.md).

## 2. Tag the release on `main`

```sh
git switch main
git pull
git tag -a v0.4.3 -m "Mumcord 0.4.3"
git push origin v0.4.3
```

The tag must be `v` plus a version `X.Y.Z` and must point to a commit on `main`. The tag alone decides the version. A tag with a suffix is only accepted as a release candidate on its milestone branch (see [Release candidates](#release-candidates)).

## 3. Wait for the workflow

Open the **Actions** tab and follow the **Release** run for the tag. It takes roughly as long as the Test builds workflow (up to about an hour). It runs:

1. **Check tag** (`scripts/release-tag.sh`): the tag is a version, the commit is on `main` (a release candidate: on its milestone branch), and a dry run of `scripts/set-version.sh` works.
2. **Generate third-party notices** from the tagged commit (see [Third-party notices](#third-party-notices)); the builds bundle them. It fails when a dependency has a licence that is not allowed.
3. **Build** on Linux, Windows and macOS. Each build job first sets the tag's version in all manifests and lock files, so the bundles, the app's About page and the diagnostics all say `X.Y.Z`. Linux jobs build the finished packages; Windows and macOS jobs only compile the app and hand it to the sign job. The build jobs never see a signing secret.
4. **Bundle and sign** (Windows and macOS): builds the installer, portable zip and DMG from the compiled app. With signing set up, the Windows app and installer and the macOS app are signed (and the macOS app notarized) automatically; nothing needs your approval. Without the signing settings the same job builds them unsigned.
5. **Smoke** test: each build is installed on a fresh machine and connects to a local test server. On macOS the test server is Mumble's official macOS server build, pinned in `scripts/smoke/mac-server.env` and checked against its SHA-256 and signature. If it cannot be downloaded or started, the macOS smoke test only checks that the app starts and shows a warning; only then check by hand that the macOS build connects.
6. **FreeBSD**: **Build FreeBSD package** builds the `.pkg` in a FreeBSD VM, **Smoke FreeBSD package** installs and tests it in a fresh VM (see [FreeBSD: package smoke test](#freebsd-package-smoke-test)).
7. **Generate SBOMs**: one software bill of materials per package type (see [SBOM](#sbom)).
8. **Create draft release**: attaches the files, the SBOMs and `SHA256SUMS`, attests their build provenance, attaches that signed attestation as `mumcord-<version>.intoto.jsonl` and writes the release notes (the download section, then the version's `CHANGELOG.md` section as "What's new", then the change list GitHub generated).
9. **Publish crates**: publishes the library crates with the tag's version (see below).

## 4. Review and publish

1. Open **Releases** on GitHub; the new release is marked **Draft**.
2. Check the notes: the fixed download and signing section, the "What's new" text from the changelog, followed by the change list GitHub generated from merged pull requests. Edit the text if needed.
3. Check that the `.exe`, `-portable.zip`, `.dmg`, `.AppImage`, `.cdx.json`, the updater files (`.app.tar.gz`, `.sig`, `latest.json`; see `docs/release-signing.md`), `SHA256SUMS` and `.intoto.jsonl` files are attached. Optionally download one and try it.
4. Click **Publish release**.
5. Publishing starts `.github/workflows/post-release.yml`, which opens the pull request "chore: sync version X.Y.Z and third-party notices" (branch `chore/sync-version-X.Y.Z`) with the released version in the manifests and lock files, the regenerated notices and the finalised `CHANGELOG.md` (the version's heading gets the tag's date, a link is added at the bottom, and an empty `## [Unreleased]` section is added on top; a section that is already dated is left alone, and running it again changes nothing), and starts CI and E2E on it. Merge it once the checks are green. It runs on publishing, not when the build finishes, so a draft you discard changes nothing; pre-releases (`-rc.1` and the like) are not synced. If it did not run, start it by hand: **Actions → Post-release sync → Run workflow** with the version. Opening the pull request needs **Settings → Actions → General → Allow GitHub Actions to create and approve pull requests**; without it the run pushes the branch and shows a warning with a link to open the pull request by hand. While the sync pull request is open, `notices.yml` does nothing (the sync contains fresh notices) and closes nothing; the sync closes an open notices pull request.

## Release candidates

A release candidate (RC) is a full release build of a coming version, made from its milestone branch before the branch is merged into `main`, so testers can install real, signed packages.

1. Make sure `milestone/0.8.0` is green in CI and E2E and that `main` is synced into it. Its `CHANGELOG.md` `## [Unreleased]` section becomes the RC's "What's new".
2. Tag the tip of the milestone branch and push the tag:

   ```sh
   git switch milestone/0.8.0
   git pull
   git tag -a v0.8.0-rc.1 -m "Mumcord 0.8.0 RC 1"
   git push origin v0.8.0-rc.1
   ```

3. The **Release** workflow runs exactly as for a release (steps 3 and 4 above): same builds, signing, notarisation, smoke tests, SBOMs, `SHA256SUMS` and attestation. It creates a **draft pre-release** named "Mumcord 0.8.0 RC 1" with a note at the top that it is a release candidate. Publish it by hand; it is marked **Pre-release** and never becomes **Latest**.
4. Fix what testers find on the milestone branch, then tag `v0.8.0-rc.2`, and so on. When the milestone is merged into `main`, release `v0.8.0` from `main` as usual.

Rules the **Check tag** step enforces before anything is built:

- `vX.Y.Z-rc.N` (N from 1) only on a commit of `milestone/X.Y.Z` that is not on `main` yet. `v0.8.0-rc.1` on `main`, `v0.9.0-rc.1` on `milestone/0.8.0` or any other suffix (`-beta.1`, `-rc.0`) fails with a message that says where the tag belongs.
- `vX.Y.Z` only on `main`, as before.

The release workflow file comes from the tagged commit, so the milestone branch must contain this workflow (sync `main` into it first).

**Who sees an RC.** Only people who download it from the Releases page.

- The in-app updater skips pre-releases unless the running app is one itself (`src-tauri/src/updater/release.rs`, tested): an RC is offered the next RC and the final release; a final release is never offered an RC. The RC has its own `latest.json` in its release folder; the final release's `latest.json` is not touched.
- The curl installer (`releases/latest/download/install.sh`) and the Homebrew tap (`Mumcord/homebrew-tap`, `gh release view` = Latest) follow **Latest**, which an RC never becomes.
- The AUR workflow, the post-release sync and the crates.io publishing skip pre-releases. The website is not changed.

**Package versions.** One source version, mapped so every package accepts it and sorts the RC before the final release:

| Package                                                | `0.8.0-rc.1` becomes                                                  | Why                                                                                                                                                                                                          |
| ------------------------------------------------------ | --------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| App (About, diagnostics), Cargo, npm, updater          | `0.8.0-rc.1`                                                          | SemVer; `0.8.0-rc.1` < `0.8.0`                                                                                                                                                                               |
| AppImage, `.dmg`, `-setup.exe`, `.deb` file names      | `Mumcord_0.8.0-rc.1_…`                                                |                                                                                                                                                                                                              |
| `.deb` package version                                 | `0.8.0~rc.1`                                                          | `~` sorts before `0.8.0`; Tauri's `0.8.0-rc.1` would sort after it. `scripts/deb-set-version.sh` rewrites it after the build.                                                                                |
| `.rpm`                                                 | version `0.8.0`, release `0.rc.1` (`Mumcord-0.8.0-0.rc.1.x86_64.rpm`) | RPM rejects `-`, and Tauri accepts only SemVer, so `0.8.0~rc.1` is not possible; Fedora's pre-release scheme `0.rc.N` sorts below the final's release `1`. Bundled with `tauri bundle` from the same binary. |
| Windows NSIS installer                                 | `0.8.0-rc.1` (file properties `0.8.0.0`)                              | The installer compares versions as SemVer, so the final installs over the RC as an upgrade.                                                                                                                  |
| macOS `CFBundleShortVersionString` / `CFBundleVersion` | `0.8.0` / `0.8.0`                                                     | Apple allows digits and dots only; `scripts/set-version.sh` writes both into `src-tauri/Info.plist`. Finder shows `0.8.0`, the app's About shows `0.8.0-rc.1`. Installing the final replaces the app.        |

There is no MSI: Windows ships only the NSIS installer and the portable zip.

Upgrading from an RC to the final release: `.deb` (`apt install ./Mumcord_0.8.0_amd64.deb`) and `.rpm` (`dnf install`/`zypper install`) see a newer version, NSIS installs over it, macOS and AppImage replace the file, and the in-app updater offers the final release.

## Release integrity

A published release must never change. Its fingerprint is `releases/<version>.json`: the tag and the commit it points to, every release asset with name, size and SHA-256 (the digest GitHub stores on upload; this covers `SHA256SUMS` and the SBOMs, and `sha256sums` repeats the hash of `SHA256SUMS`), the text and SHA-256 of the version's `CHANGELOG.md` section, and for each library crate the checksum and yanked flag crates.io reports for that version (`null` = not published for that version, as for the older releases).

- **Recording.** The post-release sync (step 4) builds the manifest with `scripts/release-manifest.sh vX.Y.Z` and commits it in the same pull request; an existing manifest is never rewritten, and the published release itself is not touched (no manifest asset is uploaded). By hand: `scripts/release-manifest.sh vX.Y.Z > releases/X.Y.Z.json` (needs `gh`, `curl`, `jq`).
- **Checking.** `.github/workflows/release-integrity.yml` runs daily and on demand (**Actions → Release integrity → Run workflow**). For every manifest it runs `scripts/release-manifest.sh --verify releases/X.Y.Z.json`, which compares the tag's commit, the assets and the crates.io data with the manifest. On a difference the run fails and opens the issue "Release integrity: vX.Y.Z changed" with the diff (an open issue gets a comment instead of a duplicate). It uses only the workflow token (`contents: read`, `issues: write`).
- **Changelog.** A released version's `CHANGELOG.md` section (from its dated heading to the next heading) is part of the release. The daily check compares the section on `main` with the manifest, and the CI check **Released changelog sections** (`scripts/ci/check-changelog-released.sh`, on every pull request) fails when a pull request changes a section whose heading already has a date. Only `## [Unreleased]` and `## [X.Y.Z] - Unreleased` may change; dating a section for the first time, as the post-release sync does, is allowed because the base still says "Unreleased". A mistake in a released entry is corrected by a note in the next version's section, not by editing the old one.
- **If it fires.** Never fix a published release in place (no re-uploaded asset, no moved tag): find out what changed and who did it, then publish a patch version. A crate can only be yanked, never replaced; yanking is also reported.
- **Prevention.** The ruleset "Protect release tags" blocks creating, updating and deleting `v*` tags; only the repository role Admin can bypass it (always), so an admin can still move a tag. Assets are not protected by it. GitHub's **immutable releases** lock a release's assets and tag once published and are available for this repository (the setting exists and is currently off): switch it on under **Settings → General → Releases → Enable release immutability** (or the organisation's settings for all repositories). Because it applies to releases published afterwards, and a draft stays editable until you publish it, the normal flow (draft, review, publish) keeps working; it makes the daily check a second line of defence for already published releases.

## FreeBSD: package smoke test

Release and release-candidate builds build the `.pkg` in a FreeBSD 15.x VM (**Build FreeBSD package**), upload it, and test it in a fresh VM (**Smoke FreeBSD package**), so a failed smoke test is re-run without building again. The fresh VM gets only the dependencies the package declares, plus the test server, Xvfb, D-Bus and bash; the smoke helpers come from the build job. Both jobs try a second time when the VM does not start, and retry `pkg install` after 30 and 60 seconds when a package mirror stalls. In the smoke VM, `scripts/smoke/freebsd.sh`:

1. Installs it with `pkg add` (without ignoring missing dependencies), checks dependencies without repairing them (`pkg check -dn`), and checks the installed package version.
2. Checks that every linked library from `/usr/local` and the three dynamically loaded GStreamer decoder packages are declared dependencies. This catches omissions even when the library happens to be installed on the machine.
3. Starts an unmodified `mumble-server` package on loopback with a disposable database, no server password and `autobanAttempts=0`.
4. Starts the installed `/usr/local/bin/mumcord` under Xvfb in an isolated profile and D-Bus session. The shared `scripts/smoke/smoke.sh` requires both a connection in the client log and the test user appearing on the server, observed by a second native client. It also requires the exact release version in the startup log. The build explicitly sets `MUMCORD_VERSION` inside the VM; the smoke job reads the version from the package's file name.

Any failure fails the job and blocks the release. Server and display diagnostics are printed on failure; temporary profiles, identities and server data are removed. The job uses Xvfb directly because FreeBSD does not ship Linux's `xvfb-run`. FreeBSD's identity store uses the encrypted profile file, so no GNOME keyring is needed.

**Shared helpers:** `smoke.sh` supports FreeBSD's XDG profile/log paths, an optional `--version` check and `--observer` in place of mumbot. The existing seeder is unchanged; its standalone Cargo package also builds `mumcord-smoke-observe`, which uses the workspace protocol to watch for the test user on loopback with a pinned server certificate and a timeout. This is needed because mumbot has no FreeBSD binary release, and its pinned source release depends on a published protocol crate whose vendored protoc does not support FreeBSD. Other platforms still use their pinned prebuilt testers. Offline regression tests for the shell helper run in the workflow/script lint job.

To repeat the package check in a disposable FreeBSD build environment (with the app's runtime dependencies already installed), additionally install `mumble-server xorg-vfbserver xdpyinfo dbus bash`, build both native helpers with `CARGO_TARGET_DIR="$PWD/target" cargo build --release --locked --manifest-path scripts/smoke/seed/Cargo.toml`, then run as root:

```sh
bash scripts/smoke/freebsd.sh "$PWD/dist-freebsd/mumcord-<version>.pkg" '<version>' \
  "$PWD/target/release/mumcord-smoke-seed" "$PWD/target/release/mumcord-smoke-observe"
```

The package must not already be installed. An optional fifth argument selects another local server port (default `64738`). This installs a real package; do not use a regular desktop as a disposable CI machine without backing up its installed package first. The **Test builds** workflow skips the FreeBSD jobs unless it is started by hand with **Also build and smoke-test the FreeBSD package** ticked (`gh workflow run test-builds.yml --ref <branch> -f freebsd=true`); such a test build packages and checks the last release's version number.

For negative checks on that disposable machine, repack a copy with `gstreamer1-plugins-opus` removed from its manifest's dependencies: the smoke must fail with `undeclared runtime dependency`, even while the decoder is installed. Repacking with only the manifest version changed must also fail: the app can still connect, but its startup log reports the original binary's version.

## Linux: GStreamer plugins and H.264

`bundleMediaFramework` (in `src-tauri/tauri.linux.conf.json`) makes Tauri's linuxdeploy GStreamer plugin copy every plugin in `GSTREAMER_PLUGINS_DIR` into the AppImage, together with their libraries. To keep the build host's H.264/H.265 (patents) and GPL-only codecs out, `.github/workflows/build-and-smoke.yml` sets `GSTREAMER_PLUGINS_DIR` to a filtered copy made by `scripts/filter-gst-plugins.sh` (it omits libgstlibav, x264, x265, OpenH264, a52dec, dtsdec, mpeg2dec, libdvdread, faac, faad). The smoke test fails if `libx264`, x264 or OpenH264 end up in the AppImage. VP9 (`libgstvpx`) stays, so YouTube plays. The build host also installs gst-plugins-bad, but the script keeps only its Opus parser (`libgstopusparse`) and video parsers (`libgstvideoparsersbad`, with `h264parse`): without them WebKit reports Opus in WebM as unsupported (YouTube refuses to play) and cannot play H.264 streams such as Twitch; the smoke test checks both are bundled. To change the list, edit `scripts/filter-gst-plugins.sh`. The plugin scanner (`gst-plugin-scanner`) must be bundled too, or the web process warns "External plugin loader failed" for every plugin; linuxdeploy only finds it on Debian-style hosts, so the workflow sets `GSTREAMER_HELPERS_DIR` from `scripts/gst-helpers-dir.sh` and the smoke test checks it is in the AppImage. The AppImage loads only its bundled plugins, with its own plugin registry in `~/.cache/app.mumcord.client/gstreamer-1.0/` (`src-tauri/src/gst_plugins.rs`).

### Bundled H.264 and AAC decoders (FFmpeg, gst-libav)

Every Linux package (AppImage, `.deb`, `.rpm`, and so the AUR package) carries Mumcord's own FFmpeg and gst-libav, so H.264 and AAC (Twitch, `.mp4` links) play on every distribution without gst-libav or RPM Fusion. `scripts/build-ffmpeg.sh` builds both from pinned, checksum-verified tarballs: FFmpeg LGPL only (no `--enable-gpl`, `--enable-nonfree` or `--enable-version3`; the script fails if any slipped in) and with `--disable-everything` plus only the H.264, AAC and AAC-LATM decoders and parsers, so it has no encoders, demuxers, network protocols or programs; gst-libav against that FFmpeg and the build host's GStreamer 1.24. gst-libav must match the GStreamer minor version of the bundled GStreamer (the script refuses another one), and gst-libav 1.24 does not build with FFmpeg 7, so FFmpeg stays on its maintained 6.1 branch. The workflow caches the result per architecture under the script's hash and checks it before the build with `scripts/smoke/check-ffmpeg.py` (what `ffmpeg -buildconf` shows, the licence and the codec list, read from the bundled libavcodec).

- **.deb and .rpm:** `src-tauri/tauri.ffmpeg.linux.json` installs the libraries into `/usr/lib/mumcord` and the plugin into `/usr/lib/mumcord/gstreamer-1.0` (RUNPATH `$ORIGIN`, so they never mix with the system's FFmpeg). At start Mumcord puts that directory in front of `GST_PLUGIN_PATH` and uses its own registry, so the bundled plugin wins over a gst-libav of the distribution; the system's GStreamer loads the 1.24 plugin as it is newer or equal. The overlay names the libraries by soname: a new FFmpeg major version changes them there and in the checks of the workflow.
- **AppImage:** the workflow adds the plugin to `GSTREAMER_PLUGINS_DIR` and sets `LD_LIBRARY_PATH` to the libraries, so linuxdeploy copies them into the AppImage's `usr/lib`.
- **Checks:** the smoke job decodes `scripts/smoke/fixtures/h264-aac.mp4` with `avdec_h264` and `avdec_aac` from each package (`scripts/smoke/check-h264-playback.sh`): through the extracted AppImage's own GStreamer, the installed `.deb` on Ubuntu 24.04 and the `.rpm` on Fedora 42 without RPM Fusion.
- **Updates:** FFmpeg security releases on the 6.1 branch: bump `FFMPEG_VERSION` and `FFMPEG_SHA256` in `scripts/build-ffmpeg.sh` (the cache key and the notices follow). The licence notices (`licenses/native.json`, `scripts/notices.js`) print both versions, the source URLs with checksums and the configure flags from the script, as the LGPL asks.
- **Local build:** `scripts/build-ffmpeg.sh src-tauri/gen/ffmpeg` on Ubuntu 24.04 (or in an `ubuntu:24.04` container), then `plugins=$(scripts/filter-gst-plugins.sh); ln -s "$PWD/src-tauri/gen/ffmpeg/gstreamer-1.0/libgstlibav.so" "$plugins/"; GSTREAMER_PLUGINS_DIR=$plugins GSTREAMER_HELPERS_DIR=$(scripts/gst-helpers-dir.sh) LD_LIBRARY_PATH=$PWD/src-tauri/gen/ffmpeg npm run tauri build -- --bundles appimage,deb,rpm --config src-tauri/tauri.ffmpeg.linux.json`.

## Static libvpx

Screen sharing encodes VP9 with libvpx. Every release bundle links a static copy into the app. Windows and macOS have no system libvpx. On Linux a package built on Ubuntu 24.04 against the shared library would need `libvpx.so.9`, which older distributions such as Debian 12 (`libvpx.so.7`) do not have, so the `.deb`, `.rpm` and AppImage would not start there. Local development builds and the Linux CI test builds (`ci.yml`) still link the distribution's shared libvpx (`libvpx-dev`, found with pkg-config): `.cargo/config.toml` sets `HWCODEC_USE_SYSTEM_LIBS=1`, so the `hwcodec` crate takes every native library that has no `*_STATIC_DIR` / `HWENC_SDK_DIR` variable from the system and stops with a message when it is missing, instead of building its own bundled sources.

1. `scripts/build-libvpx.sh <dir>` builds it. Windows: vcpkg (preinstalled on GitHub's runners) installs `libvpx:x64-windows-static-md` (static library, dynamic C runtime like Rust's default) and the script copies `include/vpx/` and `lib/vpx.lib`. macOS: the script downloads the libvpx release pinned in `LIBVPX_VERSION`, builds it for the runner's architecture into `lib/libvpx.a` (the Apple Silicon DMG is built on an arm64 runner, the Intel DMG on an Intel runner; x86_64 assembly needs `nasm` from Homebrew). Linux: the script builds the same pinned release for the host architecture (x86_64 runner and ARM64 runner) with `--enable-pic` into `lib/libvpx.a`; x86_64 assembly needs `nasm` or `yasm` (apt).
2. `build-and-smoke.yml` (all platforms) and `ci.yml` (Windows and macOS) cache the result in the runner's temp folder, per system and architecture. The cache key changes when the script changes and, on Windows, when the runner's vcpkg ships a different libvpx version; a cache miss rebuilds it (a few minutes).
3. The workflows then set `LIBVPX_STATIC_DIR` to that folder, and the build script of the `hwcodec` crate links `static=vpx` from `<dir>/lib` and generates the bindings from `<dir>/include`. They also set `LIBCLANG_PATH` for bindgen: LLVM on the Windows runner (`C:\Program Files\LLVM\bin`), Xcode's toolchain on macOS; on Linux bindgen finds `libclang-dev` on its own. No Linux package lists libvpx as a runtime dependency.

To update libvpx on macOS and Linux, change `LIBVPX_VERSION` in the script; the next CI run rebuilds and caches it. On Windows the version follows the runner's vcpkg. The libvpx BSD licence and patent grant are in `THIRD_PARTY_NOTICES` and in `ui/public/third-party-notices.txt`, which is built into every bundle.

To build locally on a Mac (`brew install nasm`) or on Linux (`nasm` from the distribution): `scripts/build-libvpx.sh ~/libvpx-static`, then `export LIBVPX_STATIC_DIR=~/libvpx-static` before `npm run tauri build`. Check a Linux build with `ldd target/release/mumcord | grep vpx`, which must print nothing.

## Camera background effects: bgmatte and ONNX Runtime

The camera background effects come from the [`bgmatte`](https://crates.io/crates/bgmatte) crate on crates.io, which the Mumcord team releases from its own repository ([Mumcord/bgmatte](https://github.com/Mumcord/bgmatte)); Mumcord's release workflow does not publish it. The two segmentation models are bundled in that crate, so nothing is downloaded for them. To take a new bgmatte release, raise the version in the workspace `Cargo.toml` (`bgmatte = "0.1"`) and update `Cargo.lock`.

ONNX Runtime 1.23.2 is not part of bgmatte. `crates/effects/build.rs` downloads the pinned official build per platform, checks its SHA-256 and reports the library's path; `scripts/stage-onnxruntime.js` copies it into every installer (next to `Mumcord.exe`, into the app bundle's `Frameworks`, or into `lib/mumcord` on Linux). bgmatte needs ONNX Runtime 1.23 or newer (see its README); 1.23.2 is the last release with an Intel macOS build. Its MIT licence and third-party notices are listed in `licenses/native.json`.

## Mumble plugin helper

Every desktop package carries a second program, `mumcord-mumble-plugin-host` (`crates/mumble-plugins`, spec 19). Mumcord starts one per enabled Mumble plugin and looks for it next to its own executable, then in `../lib/mumcord/` (`helper_path()` in `crates/mumble-plugins/src/spawn.rs`; the environment variable `MUMCORD_MUMBLE_PLUGIN_HOST` overrides both for development). Without it every Mumble plugin shows "Cannot be loaded". User documentation: [docs/mumble-plugins.md](docs/mumble-plugins.md).

`scripts/build-mumble-plugin-host.js` builds it and copies it to `src-tauri/gen/mumble-plugin-host/`. Tauri's before-commands run the script on every desktop system, so `npm run tauri dev` and `npm run tauri build` need no extra step; `node scripts/build-mumble-plugin-host.js --release` does it by hand.

| Package                                                                     | Where the helper is                                     | How it gets there                                                                                                                                                                                                         |
| --------------------------------------------------------------------------- | ------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AppImage, `.deb`, `.rpm` (and the AUR package, which repackages the `.deb`) | `usr/lib/mumcord/mumcord-mumble-plugin-host`            | `bundle.linux.*.files` in `src-tauri/tauri.linux.conf.json`, like the overlay library; not in `usr/bin`, so no second command appears on the user's `PATH`                                                                |
| Windows installer and portable zip                                          | `mumcord-mumble-plugin-host.exe` next to `Mumcord.exe`  | Tauri external binary (`bundle.externalBin` in the overlay `src-tauri/tauri.mumble-plugin-host.json`, passed with `--config`); `scripts/ci/package-windows-portable.ps1` takes it out of the installer with `Mumcord.exe` |
| macOS app and DMG                                                           | `Mumcord.app/Contents/MacOS/mumcord-mumble-plugin-host` | The same external binary overlay                                                                                                                                                                                          |
| FreeBSD `.pkg`                                                              | `/usr/local/lib/mumcord/mumcord-mumble-plugin-host`     | `scripts/build-freebsd-pkg.sh`                                                                                                                                                                                            |

The external binary is an overlay, not part of `tauri.conf.json`, because Tauri then requires the staged file for every compile of the app, including `cargo test` and `cargo clippy`. A local Windows or macOS package therefore needs `--config src-tauri/tauri.mumble-plugin-host.json` in the `tauri build` call, as the workflow passes it.

**Signing.** Tauri signs an external binary together with the app: on Windows through the same `signCommand` as `Mumcord.exe` (the portable packaging step fails a signed release whose helper is not signed), on macOS with the same identity, the hardened runtime and the same `src-tauri/Entitlements.plist` as the app. Tauri has one entitlements file for every executable in the bundle, so the helper does not get a smaller one of its own; it needs `com.apple.security.cs.disable-library-validation` from that file to load plugin libraries that Mumcord did not sign. The macOS smoke test checks the helper's signature, team, hardened runtime and that entitlement. On Linux and FreeBSD nothing is signed per file. Details: [docs/release-signing.md](docs/release-signing.md).

**Checks in the workflow.** The smoke jobs assert that the helper is present (and executable where the system has that notion) in the AppImage, the `.deb`, the `.rpm`, the installed Windows app, the portable zip, the macOS app and the FreeBSD package, and that its libraries resolve on Linux and FreeBSD. They do not run a plugin.

**Manual checks on Windows and macOS** (spec 19, section 11.2; the team's automated tests run on Linux only). Do them once per release that changes the helper or its packaging, on the release candidate's packages:

1. The helper is in the package next to the main program and signed (Windows: _Properties → Digital Signatures_ of `mumcord-mumble-plugin-host.exe`; macOS: `codesign -dvv` and `codesign -d --entitlements -` on `Mumcord.app/Contents/MacOS/mumcord-mumble-plugin-host`), and the app is notarized (macOS).
2. Build the in-repository test plugin on that system (`cargo build -p mumcord-mumble-plugins --example test_mumble_plugin`); install it through the file picker and by drag and drop; the consent dialog and the fingerprint are correct.
3. The plugin reaches "Running"; events arrive when a second client joins and talks.
4. The test plugin's crash mode and hang mode leave Mumcord running and connected.
5. macOS: a library that is not signed by Mumcord loads in the helper; a library downloaded with a browser (quarantine flag) loads after install or shows a clear "Cannot be loaded" message, never a silent failure.
6. Windows: the virus scanner does not block the helper; a `.dll` that needs a missing system library shows "Cannot be loaded".
7. A bundle with only a Linux library is refused with the "no version for this computer" message.

## Third-party notices

`THIRD_PARTY_NOTICES`, `ui/public/third-party-notices.txt` and `ui/public/third-party-notices.json` (the same list as structured data, shown in the app under About → Third-party licences) are generated by `scripts/generate-notices.sh`, which CI runs; nobody has to run it by hand:

- **Release**: the Release workflow regenerates both files from the tagged commit before the builds, and every bundle contains that version, so the shipped list is always correct even if the committed files are stale.
- **Main**: `.github/workflows/notices.yml` runs on every push to `main` that changes `Cargo.lock`, `package-lock.json`, `about.toml`, `licenses/` (with `licenses/native.json`, the components that are not Rust or npm packages), `scripts/notices.js` or the script (and by hand via **Run workflow**). When the files change, it opens or updates the pull request "chore: regenerate third-party notices" from the branch `chore/regenerate-notices` and starts CI and E2E on it, because a pull request opened by a workflow starts no checks by itself. Review and merge it like any other pull request. Opening the pull request needs **Settings → Actions → General → Allow GitHub Actions to create and approve pull requests**; without it the run pushes the branch and shows a warning with a link to open the pull request by hand. When `main` is up to date again, the workflow closes an open notices pull request.

**Licence policy**: the script fails when a dependency uses a licence that is not allowed: Rust crates must match `accepted` in `about.toml`, npm production packages `npm_allowed` in the script. The error names the package and its licence. Replace the dependency, or add the licence to the list only after checking that it is compatible with the AGPL-3.0.

The tool versions are pinned in `scripts/license-tools.env`; CI installs them from there and caches them. To run the script locally, install the same cargo-about (`cargo install cargo-about --version <version> --locked --features cli`) and run `npm ci` first. The "native libraries" section (libvpx, PipeWire, GStreamer, WebKitGTK, source offer) is written in the script; update it when bundled native libraries change.

## SBOM

Every release has one CycloneDX 1.5 JSON SBOM per package type whose contents differ, named `mumcord-<version>-<platform>.cdx.json`: `appimage-x86_64`, `appimage-aarch64`, `deb-rpm-x86_64`, `deb-rpm-aarch64` (the `.deb` and `.rpm` have the same contents), `windows-x86_64` (the installer and the portable zip carry the same `Mumcord.exe`), `macos-aarch64` and `macos-x86_64`. They are listed in `SHA256SUMS` and covered by the build provenance attestation (`gh attestation verify <file> --repo Mumcord/mumcord`).

The attestation itself is attached to every release as `mumcord-<version>.intoto.jsonl`: one Sigstore bundle per line (a single line today) whose signed in-toto statement names every file in `SHA256SUMS` with its SHA-256. It allows an offline check (`gh attestation verify <file> --repo Mumcord/mumcord --bundle mumcord-<version>.intoto.jsonl`) and is what OpenSSF Scorecard's "Signed-Releases" check counts as provenance. It is not listed in `SHA256SUMS`, because it is made from that list; its own signature protects it, and `releases/<version>.json` records its hash like every other asset.

Each SBOM lists the Rust crates compiled for that platform (`cargo-cyclonedx`, without build and dev dependencies; also the Mumble plugin helper program and, on Linux, the in-game overlay layer), the npm production packages of the UI (`@cyclonedx/cyclonedx-npm` from `package-lock.json`), libopus as vendored by the `opusic-sys` crate, libvpx (the version in `scripts/build-libvpx.sh`, on Windows the runner's vcpkg version) and, for the AppImage, WebKitGTK and GStreamer with the versions of the build host and every plugin kept by `scripts/filter-gst-plugins.sh`. The build jobs record the native libraries with `scripts/sbom-native.sh`; the **Generate SBOMs** job runs `scripts/generate-sbom.sh`, which calls the tools and merges their output with `scripts/sbom-merge.js`. System components the packages only load from the host (WebKitGTK for `.deb`/`.rpm`, WebView2 on Windows, WebKit on macOS) and the other libraries linuxdeploy copies into the AppImage are not listed.

To try it locally (cargo-cyclonedx from `scripts/license-tools.env`): write a native list with `scripts/sbom-native.sh > native/sbom-native-linux.txt` (Linux needs `GSTREAMER_PLUGINS_DIR=$(scripts/filter-gst-plugins.sh)`), then run `PLATFORMS="appimage-x86_64 deb-rpm-x86_64" scripts/generate-sbom.sh 0.0.0 native out`. `cyclonedx validate --input-file <file> --input-version v1_5` (cyclonedx-cli) checks the result.

## Publishing the library crates (crates.io)

The library crates `mumcord-codec` (`crates/codec`), `mumcord-store` (`crates/store`), `mumcord-audio` (`crates/audio`) and `mumcord-p2p` (`crates/p2p`) are published on crates.io with the app version, and so are the plugin crates `mumcord-plugin-sdk` (`crates/plugin-sdk`, the SDK plugin authors depend on), `mumcord-plugins` (`crates/plugins`, the plugin runtime) and `mumcord-plugin` (`tools/mumcord-plugin`, the CLI authors install with `cargo install mumcord-plugin`). Codec, store and the SDK are independent, and so is p2p (its protocol dependency [`mumble-client-protocol`](https://github.com/Mumcord/mumble-client-protocol) is released from its own repository); audio depends on codec, `mumcord-plugins` on store and the CLI on `mumcord-plugins` and store, so those wait for them. The **Release** workflow does it automatically in its last job, after the draft release exists; tags with a pre-release suffix (such as `-rc.1`) are skipped. Each job of `publish-crates.yml` first runs `scripts/set-version.sh` with that version, which also sets the requirements of the internal crates (`mumcord-codec`, `mumcord-store`, `mumcord-plugins`, `mumcord-plugin-sdk`) to the minor series, e.g. `0.4`, so the crates that depend on them find their dependencies on crates.io. `mumcord-plugin new` asks for the SDK of its own minor series from crates.io. Each crate is checked on its own: a version that is already on crates.io is skipped with a notice, since published versions can never be replaced.

To publish a release's crates without a new release, run the **Publish crates** workflow from the Actions tab and pick the release tag under "Use workflow from"; it publishes that tag's version. Left empty on `main`, the version input falls back to the latest release tag, and the crates are built from `main`'s code. It needs the repository secret `CARGO_REGISTRY_TOKEN` (a crates.io API token). Check a package locally with `cargo publish -p <crate> --dry-run --locked` (for a crate with internal dependencies this only works once their matching versions are on crates.io, e.g. `mumcord-codec` for `mumcord-audio`). `cargo package -p <crate> --no-verify --list` shows what goes into the package. Each crate must stay self-contained: only crates.io dependencies and no files outside its own directory. The SDK therefore carries a copy of the plugin API in `crates/plugin-sdk/wit/<version>/`; the canonical files are in `crates/plugins/wit/<version>/` (one folder per API minor, `1.0.0` and `1.1.0`), and a test fails when the two differ, so copy every WIT change over.

## AUR package (Arch Linux)

The `mumcord-bin` package on the Arch User Repository repackages the release `.deb` (the Arch packages `webkit2gtk-4.1` and friends are used instead of the bundled copies an AppImage would carry). `.github/workflows/aur.yml` updates it automatically when you click **Publish release** (step 4); pre-releases are skipped. Without the secret below the job skips itself, so nothing breaks.

One-time setup:

1. Create an account on <https://aur.archlinux.org>.
2. Create a key pair just for this: `ssh-keygen -t ed25519 -f aur-key -C mumcord-ci -N ""`. Add `aur-key.pub` under **My Account > SSH Public Key** on the AUR.
3. Create the package once by hand: `git clone ssh://aur@aur.archlinux.org/mumcord-bin.git`, copy `packaging/aur/PKGBUILD` (with real version and checksums) and a `.SRCINFO` into it, commit and push.
4. In the GitHub repository add the secret `AUR_SSH_KEY` (Settings > Secrets and variables > Actions) with the content of the private key file `aur-key`. Then delete the local key files.

## Package repository (packages.mumcord.app)

The signed APT, RPM, pacman and FreeBSD repository ([user docs](docs/package-repository.md), [keys](CODE_SIGNING.md#linux-and-freebsd-package-repository)) is updated automatically when you click **Publish release** (step 4); pre-releases are skipped. `.github/workflows/package-repo.yml` rebuilds the whole site from that release's `.deb`, `.rpm` and `.pkg` (checked against `SHA256SUMS`), signs it, checks it in Debian, Ubuntu, Fedora, openSUSE, Arch and FreeBSD (a changed index or package must be rejected, then Mumcord must install), and only then deploys it to GitHub Pages. Only the newest release is kept. Without the secrets `PACKAGE_REPO_GPG_KEY` and `FREEBSD_REPO_KEY` it skips itself.

- **Publish again or an older release:** Actions → **Package repository** → **Run workflow** on `main`, optionally with a tag. A run on another branch builds and checks everything but does not deploy.
- **Hosting:** GitHub Pages of this repository (source: GitHub Actions), custom domain `packages.mumcord.app` (DNS: `CNAME packages → mumcord.github.io`). The `github-pages` environment deploys only from `main`. Pages allows a 1 GB site and about 100 GB traffic a month; if traffic outgrows that, move the same files to object storage behind the same domain, and users change nothing.

## If the workflow fails

Building, signing and smoke testing are separate jobs in `.github/workflows/build-and-smoke.yml`, connected by workflow artifacts, so most failures need no new tag:

| Failed job                                      | Typical cause                                                                                                              | What to do                                                                                                                         |
| ----------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| **Bundle and sign macos-…**                     | Apple's time stamp server or notary service did not answer (the job already tries three times)                             | **Re-run failed jobs**. Only signing (a few minutes plus notarization) and the smoke tests run again; nothing is recompiled.       |
| **Bundle and sign windows**                     | SimplySign login window or certificate did not appear, Certum's time stamp server did not answer (both retried in the job) | **Re-run failed jobs**. See [docs/release-signing.md](docs/release-signing.md#when-the-automated-login-fails) if it keeps failing. |
| **Smoke …** or **Smoke FreeBSD package**        | Flaky runner, test server download, VM or package mirror                                                                   | **Re-run failed jobs**. Only the smoke test runs again, on the same bundles.                                                       |
| **Build …** or **Build FreeBSD package**        | Compile error, dependency download, runner problem                                                                         | **Re-run failed jobs** for a passing problem; a real build error needs a fix and a new tag (below).                                |
| **Check tag**, **Generate third-party notices** | Wrong tag, version or licence                                                                                              | Fix and tag again (below).                                                                                                         |

"Re-run failed jobs" also runs the jobs that were skipped because of the failure (the smoke tests, SBOMs, the draft release), and reuses the artifacts of the jobs that passed. Uploaded build artifacts are kept for 7 days, so re-run within that time. Use **Re-run failed jobs**, not **Re-run all jobs**, which would compile everything again.

If the cause needs a code change, nothing has been published, so it is safe to start over:

1. Read the failing step in the Actions run. A failed **Check tag** step says whether the tag is not a version, the commit is not on `main`, or the version could not be set.
2. If a draft release was already created, delete it on the Releases page.
3. Delete the tag, locally and on GitHub:

   ```sh
   git tag -d v0.4.3
   git push origin :refs/tags/v0.4.3
   ```

4. Fix the problem with a normal pull request into `main`.
5. Tag the fixed `main` again (step 2).

Once a release is published, do not move or reuse its tag. Fix problems with a new version instead (for example `v0.4.4`).
