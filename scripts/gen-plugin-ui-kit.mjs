// Writes crates/plugins/assets/ui-kit-1.css, the Mumcord UI kit for plugin web pages (#691).
// The kit is not a hand copy: its rules are taken from the app's own stylesheets below, with the
// app's class names swapped for the kit's and the app's variables for the page tokens
// (`--mumcord-*`, ui/src/features/plugins/webview/pageTokens.json). Only KIT_ONLY is written by
// hand. A rule the app renames or drops makes this script fail, so the kit never drifts silently.
//
//   node scripts/gen-plugin-ui-kit.mjs           rewrite the kit
//   node scripts/gen-plugin-ui-kit.mjs --check   exit 1 if the committed kit is out of date
//
// A vitest test runs the check, so a change to a source stylesheet must regenerate the kit.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import * as prettier from "prettier";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = "crates/plugins/assets/ui-kit-1.css";

const SWITCH = ':where(input[type="checkbox"][role="switch"])';
const TEXT_FIELD =
  ':where(input:not([type]), input[type="text"], input[type="search"], input[type="email"], ' +
  'input[type="url"], input[type="password"], input[type="number"], input[type="tel"], textarea)';

/**
 * Where the kit's rules come from. `rename` maps an app selector part (a class, or a whole simple
 * selector) to the kit's; a rule is taken when one of its selectors uses only renamed parts, and
 * every listed part must be found at least once. `all` takes every rule of the file as it is.
 */
const SOURCES = [
  {
    file: "ui/src/theme/global.css",
    rename: {
      body: ":where(body)",
      "button,\ninput,\nselect,\ntextarea": ":where(button, input, select, textarea)",
      a: ":where(a)",
      "::selection": "::selection",
      ":focus-visible": ":where(:focus-visible)",
    },
    whole: true,
  },
  {
    file: "ui/src/theme/controls.css",
    all: true,
    // The app's radio rows hint on hover too; pages have plain labels.
    replace: [[":where(label, .settings-radios__option)", ":where(label)"]],
  },
  {
    file: "ui/src/app/shell.css",
    rename: { ".button": ".mc-button", ".button--primary": ".mc-button--primary" },
  },
  {
    file: "ui/src/features/settings/settings.css",
    rename: {
      ".settings-button--danger": ".mc-button--danger",
      ".settings-switch__input": SWITCH,
      ".settings-input": TEXT_FIELD,
      ".settings-group__title": ".mc-section-label",
      ".settings-radios": ".mc-options",
      ".settings-radios__option": ".mc-option",
      ".settings-dialog": ".mc-dialog",
      ".settings-dialog__backdrop": ".mc-dialog-backdrop",
      ".settings-dialog__header": ".mc-dialog__header",
      ".settings-dialog__title": ".mc-dialog__title",
      ".settings-dialog__actions": ".mc-dialog__actions",
    },
  },
  {
    file: "ui/src/components/select.css",
    rename: { ".select": ":where(select)", ".select__button": ":where(select)" },
  },
];

/**
 * The kit's own rules, after the derived ones: what the app gets elsewhere (the root size, the colour scheme) and the
 * native select's chevron, which the app draws as an element. Uses page tokens only.
 */
const KIT_ONLY = `
:where(html) {
  color-scheme: var(--mumcord-color-scheme, normal);
  font-size: var(--mumcord-root-font-size, 100%);
}

*,
*::before,
*::after {
  box-sizing: border-box;
}

:where(body) {
  margin: 0;
}

/* The app's select shows its chevron as an element; a native select draws it with gradients in
   the text colour, so it follows every theme. */
:where(select) {
  appearance: none;
  padding-inline-end: calc(var(--mumcord-space-2) + 1.25rem);
  background-image:
    linear-gradient(45deg, transparent 50%, currentcolor 50%),
    linear-gradient(135deg, currentcolor 50%, transparent 50%);
  background-position:
    right calc(var(--mumcord-space-2) + 0.3125rem) center,
    right var(--mumcord-space-2) center;
  background-size: 0.3125rem 0.3125rem;
  background-repeat: no-repeat;
}

:where(select:dir(rtl)) {
  background-position:
    left var(--mumcord-space-2) center,
    left calc(var(--mumcord-space-2) + 0.3125rem) center;
}

/* The app's dialogs sit in its own backdrop element; a page may use <dialog> instead. */
:where(dialog.mc-dialog)::backdrop {
  background: var(--mumcord-backdrop);
}

@media (forced-colors: active) {
  :where(select) {
    forced-color-adjust: none;
    border-color: ButtonText;
    background-color: Canvas;
    color: CanvasText;
  }
}
`;

const tokens = JSON.parse(
  readFileSync(join(root, "ui/src/features/plugins/webview/pageTokens.json"), "utf8"),
);
const VARS = new Map(Object.entries(tokens).map(([name, appVar]) => [appVar, `--mumcord-${name}`]));

/** Parses CSS into rules and block at-rules (comments dropped); enough for the app's sheets. */
function parse(css, file) {
  let i = 0;
  const skipComment = () => {
    const end = css.indexOf("*/", i + 2);
    if (end < 0) throw new Error(`${file}: unclosed comment`);
    i = end + 2;
  };
  const readUntil = (stops) => {
    let text = "";
    let depth = 0;
    while (i < css.length) {
      const c = css[i];
      if (c === "/" && css[i + 1] === "*") {
        skipComment();
        continue;
      }
      if (c === '"' || c === "'") {
        const end = css.indexOf(c, i + 1);
        text += css.slice(i, end + 1);
        i = end + 1;
        continue;
      }
      if (c === "(") depth += 1;
      if (c === ")") depth -= 1;
      if (depth === 0 && stops.includes(c)) return text;
      text += c;
      i += 1;
    }
    return text;
  };
  const block = () => {
    const nodes = [];
    for (;;) {
      const prelude = readUntil("{};").trim();
      const c = css[i];
      if (c === undefined || c === "}") {
        i += 1;
        return nodes;
      }
      i += 1;
      if (c === ";") continue;
      if (prelude.startsWith("@")) nodes.push({ at: prelude, children: block() });
      else {
        const body = readUntil("}");
        i += 1;
        nodes.push({ selector: prelude, body: body.trim() });
      }
    }
  };
  return block();
}

const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** One selector of a rule with the renames applied, or null when it uses other app selectors. */
function renameSelector(selector, rename, whole) {
  if (whole) return Object.hasOwn(rename, selector) ? rename[selector] : null;
  let out = selector;
  let used = false;
  // Longest first, so `.settings-dialog__title` is never read as `.settings-dialog`.
  for (const from of Object.keys(rename).sort((a, b) => b.length - a.length)) {
    const pattern = new RegExp(`${escape(from)}(?![\\w-])`, "g");
    if (pattern.test(out)) {
      used = true;
      out = out.replace(pattern, rename[from]);
    }
  }
  const leftover = out.replace(/\.mc-[\w-]+/g, "").match(/\.[a-z][\w-]*/i);
  return used && leftover === null ? out : null;
}

function renameVars(body, where) {
  return body.replace(/var\((--[\w-]+)/g, (match, name) => {
    const kit = VARS.get(name);
    if (kit === undefined) throw new Error(`${where} uses ${name}, which is no page token`);
    return `var(${kit}`;
  });
}

function pick(nodes, source, found) {
  const out = [];
  for (const node of nodes) {
    if (node.at !== undefined) {
      const children = pick(node.children, source, found);
      if (children.length > 0) out.push(`${node.at} {\n${children.join("\n")}\n}`);
      continue;
    }
    let selectors;
    if (source.all) {
      selectors = [node.selector];
      for (const [from, to] of source.replace ?? []) selectors[0] = selectors[0].replace(from, to);
    } else if (source.whole) {
      const kit = renameSelector(node.selector, source.rename, true);
      if (kit !== null) found.add(node.selector);
      selectors = kit === null ? [] : [kit];
    } else {
      selectors = node.selector
        .split(/,(?![^(]*\))/)
        .map((part) => {
          const kit = renameSelector(part.trim(), source.rename, false);
          if (kit !== null) {
            for (const from of Object.keys(source.rename)) {
              if (new RegExp(`${escape(from)}(?![\\w-])`).test(part)) found.add(from);
            }
          }
          return kit;
        })
        .filter((kit) => kit !== null);
    }
    if (selectors.length === 0) continue;
    const body = renameVars(node.body.replace(/\/\*[\s\S]*?\*\//g, ""), source.file);
    out.push(`${selectors.join(",\n")} {\n${body}\n}`);
  }
  return out;
}

export async function buildKit() {
  const parts = [];
  for (const source of SOURCES) {
    const css = readFileSync(join(root, source.file), "utf8");
    const found = new Set();
    const rules = pick(parse(css, source.file), source, found);
    for (const from of Object.keys(source.rename ?? {})) {
      if (!found.has(from)) throw new Error(`${source.file} has no rule for ${from} any more`);
    }
    for (const [from] of source.replace ?? []) {
      if (!css.includes(from)) throw new Error(`${source.file} no longer contains ${from}`);
    }
    parts.push(`/* From ${source.file} */\n${rules.join("\n\n")}`);
  }
  const head = `/*
 * Mumcord UI kit 1 for plugin web pages (plugin API 1.x, docs/plugins/ui-kit.md).
 * Generated by scripts/gen-plugin-ui-kit.mjs from Mumcord's own stylesheets; do not edit.
 * Colours, sizes and fonts come from the page tokens (--mumcord-*) Mumcord sets on every page.
 */`;
  // Last, so the select's chevron comes after the app's background shorthand.
  const css = `${head}\n\n${parts.join("\n\n")}\n\n/* Kit only */\n${KIT_ONLY.trim()}\n`;
  const options = (await prettier.resolveConfig(join(root, OUT))) ?? {};
  return prettier.format(css, { ...options, parser: "css" });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const kit = await buildKit();
  const path = join(root, OUT);
  if (process.argv.includes("--check")) {
    if (readFileSync(path, "utf8") !== kit) {
      console.error(`${OUT} is out of date: run node scripts/gen-plugin-ui-kit.mjs`);
      process.exit(1);
    }
  } else {
    writeFileSync(path, kit);
  }
}
