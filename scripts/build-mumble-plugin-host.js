// Builds the helper program that runs third-party Mumble plugins (crates/mumble-plugins,
// spec 19) before the app, and stages it for the packages.
//
// Tauri runs this from its beforeDevCommand / beforeBuildCommand on every desktop system
// (`src-tauri/tauri.conf.json`, `src-tauri/tauri.linux.conf.json`). Cargo puts the program next
// to the app executable in the same target directory, which is the first place Mumcord looks for
// it, so `npm run tauri dev` finds it without further setup.
//
// Two copies go to `src-tauri/gen/mumble-plugin-host/`, a fixed path the bundles pick the helper
// up from, because the target directory itself moves with CARGO_TARGET_DIR:
// - `mumcord-mumble-plugin-host`: the Linux packages map this file to /usr/lib/mumcord
//   (`bundle.linux.*.files` in `src-tauri/tauri.linux.conf.json`).
// - `mumcord-mumble-plugin-host-<target triple>[.exe]`: the name Tauri's `externalBin` expects
//   (`src-tauri/tauri.mumble-plugin-host.json`, the Windows and macOS packages).
//
// `--release` builds the release profile when Tauri is not the caller.
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const NAME = "mumcord-mumble-plugin-host";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

// The before-commands also run for the phone builds, which have no Mumble plugins.
const platform = process.env.TAURI_ENV_PLATFORM ?? "";
const tauriTriple = process.env.TAURI_ENV_TARGET_TRIPLE ?? "";
if (["android", "ios"].includes(platform) || /android|ios/.test(tauriTriple)) {
  console.log("Mumble plugin helper: not built for phone targets.");
  process.exit(0);
}

// Tauri sets TAURI_ENV_DEBUG to "false" only for release builds; a manual run builds debug
// unless it asks for a release build.
const release = process.env.TAURI_ENV_DEBUG === "false" || process.argv.includes("--release");

const rustc = spawnSync("rustc", ["-vV"], { encoding: "utf8" });
if (rustc.error) throw rustc.error;
const host = /^host: (.+)$/m.exec(rustc.stdout ?? "")?.[1];
if (host === undefined) {
  console.error("Could not read the host target triple from `rustc -vV`.");
  process.exit(1);
}
// Tauri names the triple it builds the app for; a manual run builds for this computer.
const triple = tauriTriple || host;

const args = [
  "build",
  "--package",
  "mumcord-mumble-plugins",
  "--bin",
  NAME,
  "--message-format=json-render-diagnostics",
];
if (release) args.push("--release");
if (triple !== host) args.push("--target", triple);

const cargo = spawnSync("cargo", args, {
  cwd: root,
  encoding: "utf8",
  stdio: ["ignore", "pipe", "inherit"],
  maxBuffer: 64 * 1024 * 1024,
});
if (cargo.error) throw cargo.error;
if (cargo.status !== 0) {
  console.error("Building the Mumble plugin helper program failed.");
  process.exit(cargo.status ?? 1);
}

const helper = cargo.stdout
  .split("\n")
  .filter((line) => line.startsWith("{"))
  .map((line) => JSON.parse(line))
  .filter((message) => message.reason === "compiler-artifact")
  .filter((message) => message.target.name === NAME)
  .map((message) => message.executable)
  .find((file) => typeof file === "string");
if (helper === undefined) {
  console.error(`Cargo did not report the Mumble plugin helper program (${NAME}).`);
  process.exit(1);
}

const extension = triple.includes("windows") ? ".exe" : "";
const staged = join(root, "src-tauri", "gen", "mumble-plugin-host");
mkdirSync(staged, { recursive: true });
// copyFileSync keeps the executable bit, which the packages take over as it is.
copyFileSync(helper, join(staged, `${NAME}${extension}`));
copyFileSync(helper, join(staged, `${NAME}-${triple}${extension}`));
console.log(`Mumble plugin helper: ${helper}`);
