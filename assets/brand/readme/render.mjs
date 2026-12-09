// Renders the README graphics: every HTML page in this folder, in each variant listed below, to a
// WebP of the same name (e.g. pillar-1600x760.html#sound-dark → pillar-sound-dark.webp), at the
// size in the file name. The pages use ../social/style.css and its bundled Archivo, so no network
// access is needed.
//
// Usage: node render.mjs
// Needs playwright-core and a Chromium build (point to them with PLAYWRIGHT_CORE and CHROMIUM if
// they are not resolvable or installed by Playwright) and ImageMagick with WebP support (`magick`),
// which turns each screenshot into a WebP at quality 86. Keep every file under 500 KB.
import { execFileSync } from "node:child_process";
import { rmSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import process from "node:process";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const { chromium } = await import(process.env.PLAYWRIGHT_CORE ?? "playwright-core");

const both = (keys) => keys.flatMap((k) => [`${k}-dark`, `${k}-light`]);
const jobs = {
  "hero-1600x800.html": ["dark"],
  "pillar-1600x760.html": both(["sound", "talk", "hear"]),
  "card-800x640.html": both(["screen", "camera", "files", "reactions"]),
  "languages-1600x640.html": ["dark", "light"],
  "phone-1600x640.html": ["dark", "light"],
};

const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM,
  args: ["--allow-file-access-from-files"],
});
try {
  for (const [file, variants] of Object.entries(jobs)) {
    const [, name, width, height] = /^(.+)-(\d+)x(\d+)\.html$/.exec(file);
    for (const variant of variants) {
      // the hero has a single (dark) variant and keeps the plain name
      const out = variants.length === 1 ? name : `${name}-${variant}`;
      const page = await browser.newPage({
        viewport: { width: Number(width), height: Number(height) },
        deviceScaleFactor: 1,
      });
      const errors = [];
      page.on("pageerror", (e) => errors.push(e.message));
      await page.goto(`${pathToFileURL(join(here, file)).href}#${variant}`, {
        waitUntil: "networkidle",
      });
      await page.evaluate(() => document.fonts.ready);
      if (errors.length) throw new Error(`${file}#${variant}: ${errors.join("; ")}`);
      const png = join(here, `${out}.png`);
      await page.screenshot({ path: png, omitBackground: true });
      await page.close();
      const webp = join(here, `${out}.webp`);
      execFileSync("magick", [png, "-strip", "-quality", "86", "-define", "webp:method=6", webp]);
      rmSync(png);
      console.log(`${out}.webp  ${Math.round(statSync(webp).size / 1024)} KB`);
    }
  }
} finally {
  await browser.close();
}
