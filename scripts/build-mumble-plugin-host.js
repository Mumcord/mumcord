// Builds the helper program that runs third-party Mumble plugins (crates/mumble-plugins,
// spec 19) before the app.
//
// Tauri runs this from `src-tauri/tauri.linux.conf.json` (beforeDevCommand / beforeBuildCommand).
// Cargo puts the program next to the app executable in the same target directory, which is the
// first place Mumcord looks for it, so `npm run tauri dev` finds it without further setup.
// Putting it into the packages is a separate step of the release build.
import { spawnSync } from "node:child_process";
import { dirname, join } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
// Tauri sets TAURI_ENV_DEBUG to "false" only for release builds; a manual run builds debug.
const release = process.env.TAURI_ENV_DEBUG === "false";

const args = [
  "build",
  "--package",
  "mumcord-mumble-plugins",
  "--bin",
  "mumcord-mumble-plugin-host",
];
if (release) args.push("--release");

const cargo = spawnSync("cargo", args, { cwd: root, stdio: "inherit" });
if (cargo.error) throw cargo.error;
if (cargo.status !== 0) {
  console.error("Building the Mumble plugin helper program failed.");
  process.exit(cargo.status ?? 1);
}
