// Builds the Windows console helper `mumcord-rpc.exe` (crates/rpc, spec 23 §8.3) before the app
// and stages it for the Windows packages.
//
// Tauri runs this from its beforeDevCommand / beforeBuildCommand (`src-tauri/tauri.conf.json`).
// Mumcord.exe is a window program and cannot print into a terminal, so `status` and readable
// errors need this small console program next to it. Only Windows ships it: on every other
// target this script does nothing.
//
// The copy goes to `src-tauri/gen/rpc-helper/mumcord-rpc-<target triple>.exe`, the name Tauri's
// `externalBin` expects (`src-tauri/tauri.helpers.windows.json`), so the installer and the
// portable zip carry it next to Mumcord.exe and the release signs it like the app.
//
// `--release` builds the release profile when Tauri is not the caller.
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const NAME = "mumcord-rpc";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

const rustc = spawnSync("rustc", ["-vV"], { encoding: "utf8" });
if (rustc.error) throw rustc.error;
const host = /^host: (.+)$/m.exec(rustc.stdout ?? "")?.[1];
if (host === undefined) {
  console.error("Could not read the host target triple from `rustc -vV`.");
  process.exit(1);
}
// Tauri names the triple it builds the app for; a manual run builds for this computer.
const triple = process.env.TAURI_ENV_TARGET_TRIPLE || host;
if (!triple.includes("windows")) {
  console.log("Remote control helper: only built for Windows.");
  process.exit(0);
}

// Tauri sets TAURI_ENV_DEBUG to "false" only for release builds.
const release = process.env.TAURI_ENV_DEBUG === "false" || process.argv.includes("--release");

const args = [
  "build",
  "--package",
  "mumcord-rpc",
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
  console.error("Building the remote control helper failed.");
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
  console.error(`Cargo did not report the remote control helper (${NAME}).`);
  process.exit(1);
}

const staged = join(root, "src-tauri", "gen", "rpc-helper");
mkdirSync(staged, { recursive: true });
copyFileSync(helper, join(staged, `${NAME}-${triple}.exe`));
console.log(`Remote control helper: ${helper}`);
