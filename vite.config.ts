import { cpSync, createReadStream, existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import { parseChangelog } from "./ui/src/features/changelog/parseChangelog";

const CHANGELOG = new URL("./CHANGELOG.md", import.meta.url);
const VIRTUAL_ID = "virtual:changelog";
const RESOLVED_ID = `\0${VIRTUAL_ID}`;

/**
 * Provides the parsed CHANGELOG.md as the module `virtual:changelog` for the "What's new" window
 * (issue #145). It lands in the JS bundle, so the window needs no request, and every build reads
 * the CHANGELOG.md of the commit it is built from.
 */
function changelog(): Plugin {
  return {
    name: "mumcord-changelog",
    resolveId(id) {
      return id === VIRTUAL_ID ? RESOLVED_ID : null;
    },
    load(id) {
      if (id !== RESOLVED_ID) return null;
      this.addWatchFile(fileURLToPath(CHANGELOG));
      const versions = parseChangelog(readFileSync(CHANGELOG, "utf8"));
      return `export default ${JSON.stringify(versions)};`;
    },
  };
}

const EMOJI_IMG = fileURLToPath(new URL("./assets/emoji/img", import.meta.url));

/**
 * Serves the bundled emoji pictures (spec 27) at /emoji/ and copies them into the build, where
 * Tauri embeds them with the other web assets. They are not imported from code: the chat builds
 * their paths from the emoji text, and each picture loads only when it is drawn.
 */
function emojiPictures(): Plugin {
  let outDir = "";
  return {
    name: "mumcord-emoji-pictures",
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
    },
    configureServer(server) {
      server.middlewares.use("/emoji/", (req, res, next) => {
        const name = (req.url ?? "").split("?")[0].replace(/^\//, "");
        const file = join(EMOJI_IMG, name);
        if (!/^[0-9a-f_]+\.webp$/.test(name) || !existsSync(file)) {
          next();
          return;
        }
        res.setHeader("Content-Type", "image/webp");
        res.setHeader("Cache-Control", "max-age=31536000, immutable");
        createReadStream(file).pipe(res);
      });
    },
    closeBundle() {
      cpSync(EMOJI_IMG, join(outDir, "emoji"), { recursive: true });
    },
  };
}

// Tauri expects a fixed dev port and serves the built UI from ../dist.
export default defineConfig({
  root: "ui",
  plugins: [react(), changelog(), emojiPictures()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    target: "es2022",
  },
});
