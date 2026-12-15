import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import pageTokens from "./pageTokens.json";

const ROOT = join(__dirname, "../../../../..");
const KIT = readFileSync(join(ROOT, "crates/plugins/assets/ui-kit-1.css"), "utf8");
const FR_6_23 = [
  "text",
  "text-muted",
  "accent",
  "danger",
  "warning",
  "success",
  "surface",
  "surface-raised",
  "border",
];

describe("UI kit for plugin web pages (#691)", () => {
  it("is generated from the app's current stylesheets, never edited by hand", () => {
    // Throws (exit 1) when a source stylesheet changed without `node scripts/gen-plugin-ui-kit.mjs`.
    execFileSync("node", [join(ROOT, "scripts/gen-plugin-ui-kit.mjs"), "--check"], {
      stdio: "pipe",
    });
  });

  it("uses only page tokens, which keep the FR-6.23 colour names", () => {
    const names = new Set(Object.keys(pageTokens).map((name) => `--mumcord-${name}`));
    names.add("--mumcord-color-scheme");
    names.add("--mumcord-root-font-size");
    for (const name of FR_6_23) expect(names).toContain(`--mumcord-${name}`);
    const used = [...KIT.matchAll(/var\((--[\w-]+)/g)].map((match) => match[1]);
    expect(used.length).toBeGreaterThan(0);
    for (const name of used) expect(names).toContain(name);
  });

  it("styles the controls the ticket lists, the Mumcord way", () => {
    for (const selector of [
      ".mc-button",
      ".mc-button--primary",
      ".mc-button--danger",
      'input[type="radio"]',
      'input[type="checkbox"]:not([role="switch"])',
      'input[type="checkbox"][role="switch"]',
      ":where(select)",
      'input[type="text"]',
      ".mc-dialog",
      ".mc-dialog__actions",
      ".mc-section-label",
      ":where(:focus-visible)",
      "@media (forced-colors: active)",
    ]) {
      expect(KIT).toContain(selector);
    }
  });
});
