# Mumcord E2E tests

UI end-to-end tests that drive the real app (real engine inside Tauri) through WebDriver, against
the local test servers in `testenv/`. Decision Q4.8; acceptance criteria in spec §11.

## Run

    npm run e2e                                              # whole suite
    npm run e2e -- --spec e2e/specs/smoke/app.e2e.ts         # one spec (args go to `wdio run`)
    MUMCORD_E2E_SHARD=2 npm run e2e                          # one CI shard (see below)

### Several shards in parallel

Build once, then start one test run per shard, each with its own run id (`MUMCORD_E2E_RUN`, 1–9):

    MUMCORD_E2E_STEP=build npm run e2e
    for n in 1 2 3; do
      MUMCORD_E2E_STEP=test MUMCORD_E2E_RUN=$n MUMCORD_E2E_SHARD=$n npm run e2e > e2e-run-$n.log 2>&1 &
    done
    wait

Run n gets its own Xvfb display (`:99+n`), tauri-driver/WebKitWebDriver ports (`4444+2n`,
`4445+2n`), overlay socket, home dir (`<cache>/home-<n>`: keyring, bot certificates), test server
ports (`MUMCORD_PORT_BASE`, default `40000+1000n`) and compose project (`e2e-<n>`). Keep the port
base in the 4xxxx range: the default 64738 plus the netsim offsets overflows above ~65400.

`run.sh` locks `<cache>/run.lock` itself, so no `flock` around `npm run e2e` is needed: a build or
a run without a run id (default servers and ports) takes the lock alone; runs with a run id share
it, so a build (from another checkout, too) waits until they are done instead of replacing the
binaries under them. A run id needs `MUMCORD_E2E_STEP=test`. 2–3 parallel runs work on a 16-core
machine; more invite timing flakes in the voice and packet-loss specs.

### Sound for the share-sound specs (spec 07, AC-7.61 to 7.66)

The container starts a sound daemon per run, in the run's own `XDG_RUNTIME_DIR`:
`MUMCORD_E2E_AUDIO=pipewire` (default) runs PipeWire and WirePlumber with a null sink `e2e-sink` as
the output; `pulse` runs only PulseAudio (no PipeWire: AC-7.66); `none` starts nothing.

- `helpers/pwapps.ts`: `startTestApp("Test App A", 440)` plays a tone under that
  `application.name`. Each app is its own copy of `pw-cat` (own binary), so apps differ in name
  and binary like real ones. `stopTestApps()` cleans up. `tonePower`, `dominantFrequencies` and
  `receivedFrequencies(outWav, [440, 880, 1000])` report which tones are audible in the receiving
  app's file-backend output (`audio: "file:<in>:<out>"`); this is the receiving-side report.
- Test hook `sharePick` of `hookEnv` (`MUMCORD_TEST_SHARE_PICK`, debug builds only): the test
  backend has no window picker, so the spec feeds the pick: `"screen"` (desktop sound without
  Mumcord), `"window:Test App A"` (app hint; a clear match shares only that app and the streams it
  opens later) or `"window"` (no hint: the "Which app's sound?" list opens, as on a real Linux
  share). The sound is the real PipeWire capture. Without the hook a test share has no sound capture.

Requires only Docker (user in the `docker` group) and `npm ci` on the host. Everything else runs
in the `mumcord-e2e` image, because Arch's webkit2gtk ships without `WebKitWebDriver`.

Runtime (16-core dev machine): cold ~5 min (image build ~3 min, first full debug build of app
and netsim ~1.5 min, smoke spec a few seconds); warm ~15 s without code changes, plus the incremental
rebuild otherwise. In CI expect roughly 3–4x that. Build caches (cargo registry, target dir, bot
certificates) live in `~/.cache/mumcord-build/e2e/` (override with `MUMCORD_E2E_CACHE`), never in `target/` or `/tmp`.

Each checkout (main checkout or git worktree) gets its own cargo target dir
`<cache>/targets/<hash>`, where `<hash>` is derived from the checkout's path; `run.sh` prints it at
start (`e2e target dir: …`), and `<hash>/.worktree` names the checkout. Cargo decides freshness by
file mtimes, so a target dir shared between worktrees made one branch's build look up to date for
another and tested stale code. Repeated runs of the same checkout reuse its target dir; the cargo
registry, native libraries and test homes stay shared. `MUMCORD_E2E_TARGET` overrides the target
dir; CI (one checkout) keeps `<cache>/target`. `CARGO_BUILD_JOBS` is passed into the container when
set. A target dir takes several GB; remove those whose checkout is gone with:

```sh
for d in ~/.cache/mumcord-build/e2e/targets/*/; do [ -d "$(cat "$d.worktree" 2>/dev/null)" ] || rm -rf "$d"; done
```

`rm -rf ~/.cache/mumcord-build/e2e/targets` removes all of them (the next run of each checkout
rebuilds from scratch). The old shared `~/.cache/mumcord-build/e2e/target` is no longer used
locally and can be deleted once no run uses it.

## How it works

- `e2e/run.sh` (host): builds the image from `e2e/Dockerfile`, creates `testenv/.env` with a random
  SuperUser password if missing, and starts the container.
- **Network:** the container uses `--network host`, so the app, bots and netsim reach the test servers
  on `localhost:64738–64742` exactly like on the host. netsim uses 64800 (proxy) and 64801
  (control); all of these move with `MUMCORD_PORT_BASE`.
- **Test servers:** the host's Docker socket is mounted and the repo is mounted at its host path, so
  helpers call `testenv/up.sh` / `reset.sh` / `docker restart` from inside the container.
- `e2e/container-run.sh` (inside): session D-Bus, unlocked gnome-keyring (Secret Service, which the
  app uses for the identity and server passwords), Xvfb on `:99` (`:99+n` for run id n), then builds the app
  (`tauri build --debug --no-bundle --features test-backend`; `MUMCORD_E2E_APP_FEATURES`
  replaces the feature list, see "Build flags" in `CONTRIBUTING.md`), `netsim`, the test game plugin
  (`crates/positional/examples/test_plugin.rs`) and `headless_check`, fetches the test bot (the
  [mumbot](https://github.com/Mumcord/mumbot) release pinned in `scripts/mumbot.env`, via
  `scripts/fetch-mumbot.sh`), then runs `wdio run e2e/wdio.conf.ts`.
- **Audio:** no sound server. The app is built with the `test-backend` feature and the env
  `MUMCORD_AUDIO_BACKEND` picks `null` (default: silence in, discard out) or
  `file:<in.wav>:<out.wav>` (mic plays `in.wav`, speakers record to `out.wav`, 48 kHz mono 16-bit);
  `file-stereo:<in.wav>:<out.wav>` records the speakers in stereo (positional audio checks).
  `MUMCORD_ECHO_REFERENCE=file:<wav>` (48 kHz) stands in for the sound of the output device that
  "Also remove other apps' sound" captures (specs/20): the file plays in step with the microphone
  file, and a file `<wav>.fail` next to it breaks the capture until it is removed. Without the
  variable and without PipeWire the switch is disabled with "Needs PipeWire".
- **Window manager, Vulkan:** no window manager runs by default; specs that need one start
  `openbox` themselves (overlay on-top check). lavapipe (software Vulkan) lets
  `crates/overlay-layer/examples/headless_check` render through the in-game overlay layer.
- **Fresh install per spec file:** each spec file gets a new profile (`XDG_DATA_HOME`/`CONFIG`/`CACHE`
  in a temp dir) and an empty keyring. Spec files run one at a time (shared servers, keyring, ports).
- **CI shards:** `.github/workflows/e2e.yml` builds the image and the binaries once
  (`MUMCORD_E2E_STEP=build`), shares them as an artifact, and runs the shards of `e2e/shards.json`
  in parallel jobs (`MUMCORD_E2E_STEP=test MUMCORD_E2E_SHARD=<n>`, each runner with its own test
  servers). The binary artifact includes `camera-backgrounds/` and the `.cargo-lock` marker
  Tauri needs to find those resources beside a Cargo-built executable on Linux. The "Linux E2E"
  job fails if the build or any shard failed. A push to main runs only
  the build job, to keep its caches warm for pull requests (which only restore caches).
- **Shard balance:** ten shards, balanced by the measured CI duration of each spec file
  (`e2e/spec-durations.json`). The longest spec (network resilience, ~5 min in CI) is pinned alone
  to shard 1 and sets the floor. The relay specs (the ones that call `relayenv.startRelay`) go to as
  few shards as the balance allows, first in their shard and ordered by relay profile, because only
  those shards load the relay images and the specs share one relay environment there. The others
  are spread longest-first onto the emptiest shard. `scripts/e2e-shards.js` rewrites `shards.json`:

      node scripts/e2e-shards.js                                 # rebalance (e.g. after adding a spec)
      node scripts/e2e-shards.js --measure <run-id> [<run-id>…]  # re-measure from CI runs first
      node scripts/e2e-shards.js --shards 12                     # change the number of shards

  Every shard job uploads the durations of its passed spec files (`e2e-durations-shard-<n>`,
  written by `wdio.conf.ts`); `--measure` downloads them with the `gh` CLI and keeps the median per
  spec (take ~5 recent passed E2E runs from `gh run list --workflow e2e.yml --status success`). A
  spec without a measured duration counts with the median. A run with `MUMCORD_E2E_SHARD` set fails
  while `shards.json` and the spec files disagree. When changing the number of shards, also change
  the job matrix in `e2e.yml` (the script warns).

- **Relay environment:** `relayenv.startRelay(profile)` starts the mumpeer testenv or switches the
  running one to the profile; the spec files of a run share it, and `wdio.conf.ts` stops it at the
  end. An idle environment with the same profile is reused as is. Registering a user
  (`files.registerOnServer`) marks the server dirty, and the next `startRelay` wipes its data first,
  so every spec file starts on an empty server and still runs alone. CI builds the mumpeer and
  relay bot images once per pinned commit pair (job "E2E relay images") instead of in every shard.

- **Failures:** screenshot, page source and Mumcord's redacted diagnostic log files go to
  `e2e/artifacts/` (git-ignored); CI uploads them for every running client (`-B` / `-C` for the
  extra clients). Identities, keyrings and profile databases are never copied. axe reports land
  there too.
- **Server readiness:** `testenv.up`, `reset`, `start` and `restart` wait for a TLS handshake
  against the local server after the container command returns. A running Docker container alone
  does not mean Mumble is accepting connections yet.

## Writing specs

Put specs in `e2e/specs/<area>/<name>.e2e.ts` (mocha `describe`/`it`, WebdriverIO `browser`/`$`/`expect`
from `@wdio/globals`). Import helpers from `e2e/helpers/index.ts`:

| Helper                                                                                     | What it does                                                                                                     |
| ------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------- |
| `testenv.up(svc, {cert})`, `testenv.reset(svc, {cert})`                                    | start / reset a server (`v15`, `v15b`, `v14`, `v13`, `limit`; cert `A`/`B`). `reset` drops clients.              |
| `testenv.stop/start/restart(svc)`, `testenv.ports`                                         | container control for reconnect tests; port map                                                                  |
| `bot([...cmd], {name, port, cert, superuser, timeout, hold})`                              | runs one `mumbot` subcommand; throws unless exit 0                                                               |
| `botInBackground([...cmd], opts)`                                                          | long-running bot (`--hold`, `script` via `.send(line)`); `.done`, `.stop()`                                      |
| `botOn(svc, cmd, opts)`, `botOnAll(svcs, cmd, opts)`, `botInBackgroundOn(svc, cmd, opts)`  | bots by service name (`v15`, `v15b` …); `botOnAll` connects to several servers at once                           |
| `netsim.start(svc)`, `netsim.ctl(...args)`, `netsim.stop()`                                | proxy `127.0.0.1:64800` → server; e.g. `ctl("loss","both","10")`, `ctl("block-udp","on")`                        |
| `netsim.startProxy(svc, {listen, control})`                                                | extra proxy (own `ctl`, `stop`, `listenPort`), e.g. a bot behind its own proxy: `bot(cmd, {port: p.listenPort})` |
| `testenv.address(svc)`, `testenv.project`                                                  | `localhost:<port>` for the add-server form; compose project (`MUMCORD_PROJECT`)                                  |
| `app.restart({freshProfile, audio, env, args})`                                            | quit and restart app A (keeps the profile unless `freshProfile`; `env`/`args`: extra app env / CLI arguments)    |
| `app.profile(id)`                                                                          | profile root of instance `"a"` (default) or `"b"` (check files in `data/app.mumcord.client/` etc.)               |
| `apps.startB(opts)`, `apps.restartB(opts)`, `apps.stopB()`                                 | second client B (see "Two clients"); `startB` uses a fresh profile unless `freshProfile: false`                  |
| `apps.startC(opts)`, `apps.restartC(opts)`, `apps.stopC()`                                 | third client C, same as B                                                                                        |
| `apps.onB(async () => …)`, `apps.browserB()`                                               | run helpers against B (globals `browser`/`$`/`$$` point at B inside); B's raw WebDriver session                  |
| `apps.onC(async () => …)`, `apps.browserC()`                                               | the same for C                                                                                                   |
| `relayenv.startRelay(profile, opts)`, `relayenv.stopRelay()`, `relayenv.relay()`           | mumpeer test environment (see "Relay test environment")                                                          |
| `relayenv.hookEnv({...})`                                                                  | test-hook env of spec 07 for the `env` option                                                                    |
| `apps.pluginEnv({registryKey, registryUrl, fakeAppVersion, forceDailyCheck, fastBackoff})` | plugin test env for the `env` option (see "Plugin test environment")                                             |
| `app.invoke(command, args)`                                                                | calls a Tauri command of the app and returns its result (state the UI does not show)                             |
| `axe.scan(label, options)`, `axe.summarize(violations)`                                    | axe-core WCAG 2.2 AA scan of the current screen; returns violations                                              |
| `bin`, `repoRoot`, `artifactsDir`                                                          | paths to binaries (incl. the test game plugin and `headless_check`) and folders                                  |

The test servers are not started automatically: call `testenv.up("v15")` (or `reset`) in a
`before` hook of specs that need them. Use `bot(["expect", "user", "Tester"])`-style checks to
verify what other users see.

## Two clients

Some criteria need two Mumcord users (plugin messaging, blocking). Every spec has instance **A**
(the normal wdio session, `browser`/`$`). `apps.startB()` starts instance **B** next to it (and
`apps.startC()` a third client **C**, for file sharing and broadcasts; everything below holds for
both):

```ts
await completeWizard("Alice");
await addAndConnect();
await apps.startB();
await apps.onB(async () => {
  await completeWizard("Bob");
  await addAndConnect();
});
await personRow("Bob").waitForDisplayed();
```

- **Isolation:** B has its own profile dir, its own tauri-driver/WebKitWebDriver ports
  (`4544+2n`/`4545+2n` for run id n; C: `4644+2n`/`4645+2n`), its own overlay socket name, and its own session D-Bus with
  its own unlocked gnome-keyring (keyring file inside B's profile). The private bus is what lets a
  second app start at all: the app's single-instance lock is a D-Bus name, and on a shared bus B
  would hand over to A and exit (and share A's identity).
- **Processes:** everything an instance starts carries `MUMCORD_E2E_INSTANCE=a|b` in its
  environment, so `app.restart()` never kills B and `apps.restartB()` never kills A. B is stopped
  after each spec file and at the start of the next one.
- **`onB`:** points the `@wdio/globals` exports at B for the duration of the callback, so every
  existing UI helper works for B. Keep A and B steps sequential: never mix an `onB` call and A
  commands in one `Promise.all`. Elements fetched inside `onB` stay bound to B.
- **Cost:** two WebKit apps need about twice the memory and CPU; start B only in specs that need it.

## Relay test environment

Specs for relay allowed uses, file sharing and screen sharing need a relay. `relayenv.startRelay(profile)`
starts the `testenv/` of the mumpeer repo (Mumble server `relay.port`, relay, API, relay bot) with one of
the profiles `all`, `no-files`, `no-screen`, `no-images`, `no-broadcast` or `old` (`old` needs
`{ image, botImage }` of the previous release) and sets `MUMCORD_E2E_RELAY_HOST` /
`MUMCORD_E2E_RELAY_PORT`. Call `relayenv.stopRelay()` in `after`. The first start builds the mumpeer
image (minutes). `relayenv.relayStatus()` reads the relay's `/v1/status`.

- **Checkout:** `MUMPEER_DIR`, default a `mumpeer` folder next to this repo; `run.sh` mounts it into the
  container. Without it `relayenv.relayAvailable()` is false and specs skip themselves (CI).
- **Parallel runs:** `MUMPEER_PORT_BASE` / `MUMPEER_PROJECT` (run n of `MUMCORD_E2E_RUN` gets
  `45000+100n` and `e2e-n-mumpeer`).
- **Registration:** the relay bot hands out tokens to registered users only. File sharing specs call
  `relayenv.resetRelayData()` before their first `startRelay` and in `after` (an empty server, so names stay free for later specs) and
  register every client with `files.registerOnServer()` (helpers/files-ui.ts).
- **Real drops:** `files.dropFiles(id, paths)` drags files onto a client's chat with an XDND source
  (helpers/x11-drop.py), the same GTK path as a file manager; `files.pickInFileDialog` drives the system
  file picker. Every client has its own Downloads folder (`app.downloadsDir(id)`).
- **Test hooks:** `env: relayenv.hookEnv({ fileExpirySeconds, fileCorrupt, fileStallAfterBytes,
encoderProbe, svtSelftest, encodeDelayMs, onBattery, noWebcodecsAv1, keepOldKey, pluginSavePath,
pluginPickPath })` for `app.restart`/`startB`/`startC`; debug builds only. `pluginSavePath` /
  `pluginPickPath` answer the plugin save dialog and picture picker (spec 09 `files.save`,
  `files.import-picture`) with a path or `"cancel"`.

## Plugin test environment

Pass `env: apps.pluginEnv({...})` to `app.restart`, `apps.startB` or `apps.restartB`, and
`args: ["--no-plugins"]` to start without plugins. The variables are read by debug builds only;
release builds ignore them.

| Variable                                | `pluginEnv` field | Purpose                                                            |
| --------------------------------------- | ----------------- | ------------------------------------------------------------------ |
| `MUMCORD_PLUGIN_REGISTRY_KEY`           | `registryKey`     | public minisign key of the run's fixture registry (FR-6.53)        |
| `MUMCORD_PLUGIN_REGISTRY_URL`           | `registryUrl`     | base URL of the fixture registry (`mumcord-plugin serve-registry`) |
| `MUMCORD_PLUGIN_TEST_APP_VERSION`       | `fakeAppVersion`  | fake app version, triggers the per-version re-hash (AC-6.21)       |
| `MUMCORD_PLUGIN_TEST_FORCE_DAILY_CHECK` | `forceDailyCheck` | `1`: run the daily revocation/update check at start (AC-6.20)      |
| `MUMCORD_PLUGIN_TEST_FAST_BACKOFF`      | `fastBackoff`     | `1`: shorten the crash back-off timers (AC-6.8)                    |

The signing key pair is generated per run with `mumcord-plugin keygen` into the run's cache dir and
is never committed.

`registry.start()` runs `scripts/e2e-plugin-registry.sh`, which builds the CLI, the safety fixtures
(`crates/plugins/tests/fixtures/safety`) and the test plugins (`e2e/fixtures/plugins`). The image
has no wasm32 target, so CI builds them on the runner with
`scripts/e2e-plugin-registry.sh --build-only <dir>` and sets `MUMCORD_E2E_PLUGIN_PACKAGES=<dir>`:
`e2e/run.sh` mounts the folder into the container and the script takes the CLI and packages from
it. The same works locally.

### Test plugins, not the official plugins

The plugin specs here test the platform (install, permissions, registry and signatures, updates,
safe mode, rendering, the strip, suggestions) with plugins made for the tests, so Mumcord's E2E
suite never depends on the official plugins. Their own behaviour (Poll, Dice roller, Echolings,
Mumbot Music, EVE fit) is tested in [Mumcord/plugins](https://github.com/Mumcord/plugins) against a
pinned Mumcord release.

| Test plugin                                      | Registry                          | What it is for                                                                              |
| ------------------------------------------------ | --------------------------------- | ------------------------------------------------------------------------------------------- |
| `fx-strip` "Fixture Strip"                       | official                          | a panel with an animated button (strip icon, render checks) and a chat plugin's permissions |
| `echolings` "Fixture Highlight"                  | official                          | the same code under the id Browse highlights first (FR-6.59), also a deep-link target       |
| `test-quit-save` "Fixture Quit Save"             | official, published by its spec   | saves a value to its storage in `stop()`: a system quit signal stops the plugins (#748)     |
| `fx-*` in `crates/plugins/tests/fixtures/safety` | mostly the third-party repository | misbehaving and edge-case plugins (limits, back-off, web view, updates)                     |

A new test plugin is a folder under `e2e/fixtures/plugins` with a `manifest.json`, `i18n/en.json` and a Rust crate on
the in-repo SDK (`crates/plugin-sdk`). The script builds every folder; a package whose id starts
with `fx-` goes to the third-party repository unless the script's `case` lists it as official.

## Native FreeBSD checks

The standalone runner uses the native release binary, two disposable profiles, a private D-Bus,
private Xvfb and an unmodified loopback Mumble server. It does not use Docker, the installed app,
the normal profile or the desktop user's keyring. Install the native build dependencies and run
`npm ci` first; runtime prerequisites are Xvfb, WebKitWebDriver-4.1, D-Bus and mumble-server.

```sh
node --test e2e/freebsd/gpu.test.mjs
node e2e/freebsd/smoke.mjs target/release/mumcord
```

On the Intel `drm-66-kmod` machine, run from the real X11 desktop's terminal with `DISPLAY` and
`XAUTHORITY` inherited. This adds a ten-minute receiving-video endurance check:

```sh
node e2e/freebsd/smoke.mjs target/release/mumcord --gpu
```

GPU mode additionally needs `glxinfo` (mesa-demos), `cc`, pkg-config and the X11 headers/library.
Only the receiver appears on the real desktop; its sender stays on private Xvfb to avoid filming
the receiving window recursively. Both clients join voice with microphones muted for the check.
Hardware evidence uses Intel's renderer plus the receiver's native DRM device/Mesa mappings,
not WebKit's generic WebGL renderer name. Colour statistics prove that the normal receiver's
visible picture keeps changing; no real-desktop screenshots are retained.

Run on an otherwise idle machine. GPU mode requires at least 4 GiB estimated memory headroom
(FreeBSD free plus inactive pages) before starting. A one-second guard stops only the test clients
if that estimate falls below 1 GiB, their summed RSS exceeds 3 GiB, or the run exceeds fifteen
minutes. The separate 256 MiB warm-up-to-final-minute median growth limit remains unchanged.
The check rejects new
kernel GPU faults or OOM kills, a restarted
WebKit process, frozen pictures, lost connections and continued receiving-memory growth after
warm-up. Summed RSS includes shared mappings, so it is a conservative safety limit, not unique
physical-memory accounting. Logs, colour statistics and memory samples go to ignored
`e2e/artifacts/freebsd-gpu/`; profiles, identities, server data and the compiled pixel probe are
removed when the runner exits. An interrupted or guarded run is a failure, never a shortened
endurance pass.
