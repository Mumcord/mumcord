import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

function rule(css: string, selector: string): string {
  const start = css.indexOf(`\n${selector} {`);
  expect(start).toBeGreaterThan(-1);
  return css.slice(start, css.indexOf("}", start));
}

describe("chat.css composer layout", () => {
  it("leaves room above the bar for the formatting pill's overhang below the reply bar (#1102)", () => {
    const css = readFileSync(resolve(process.cwd(), "ui/src/features/chat/chat.css"), "utf8");
    // The pill hangs exactly the overhang over the bar's top edge ...
    expect(rule(css, ".chat-format")).toContain("top: calc(-1 * var(--format-pill-overhang))");
    // ... and the bar's top margin, which collapses with the reply bar's bottom margin, is larger,
    // so the pill never covers the "Replying to" text.
    expect(rule(css, ".chat-composer__bar")).toMatch(
      /margin-top: calc\(var\(--format-pill-overhang\) \+ var\(--space-\d\)\)/,
    );
  });
});

describe("chat.css reply and edit strip", () => {
  it("lays the strip over the list and gives the list room under the newest message (#1111)", () => {
    const css = readFileSync(resolve(process.cwd(), "ui/src/features/chat/chat.css"), "utf8");
    const strip = rule(css, ".chat-composer__reply");
    expect(strip).toContain("position: absolute");
    expect(strip).toContain("bottom: 100%");
    expect(strip).toContain("height: var(--chat-strip-height)");
    expect(rule(css, ".chat-list--strip-open")).toContain(
      "padding-bottom: calc(var(--space-2) + var(--chat-strip-height))",
    );
  });
});

describe("chat.css composer height", () => {
  it("keeps the message box the same height focused and unfocused (#1123)", () => {
    const css = readFileSync(resolve(process.cwd(), "ui/src/features/chat/chat.css"), "utf8");
    // The room for the formatting pill over the first line is always there: grown only on focus,
    // it made the box taller and moved the messages above it.
    expect(rule(css, ".chat-composer__input")).toContain("--composer-pad-top: 1.125rem");
    const focusRules = css.match(/[^}]*:focus[^{]*\{[^}]*\}/g) ?? [];
    for (const focusRule of focusRules) {
      expect(focusRule).not.toMatch(/padding|--composer-pad-top|min-height|height:|border-width/);
    }
  });
});
