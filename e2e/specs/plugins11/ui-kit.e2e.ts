// Issue #691: the plugin UI kit and the theme tokens of plugin web pages, with the `test-surface`
// fixture (third-party fixture repository, scripts/e2e-plugin-registry.sh):
//
//   - every plugin page gets Mumcord's theme tokens as `--mumcord-*` variables on <html> and
//     `data-mumcord-theme`; a page that does not opt in loads nothing of the kit and keeps its
//     own look (side.html);
//   - a page that links `/.mumcord/ui-kit-1.css` (kit.html, plain HTML, no page CSS) is styled
//     like the app: the primary button uses the app's `--color-primary-bg`, radios are drawn
//     round, `role="switch"` checkboxes are 40 px wide, Tab shows a focus ring;
//   - a theme change of the app reaches the open page live (tokens, `data-mumcord-theme`,
//     `--mumcord-color-scheme`) without reloading it.
//
// Manual: the same on Windows and macOS (native child webviews there), the high-contrast theme.
import { $, browser, expect } from "@wdio/globals";
import { pluginenv } from "../../helpers/index.ts";
import { pickThemeMode } from "../../helpers/settings-ui.ts";
import { panelButton, setUp } from "../../helpers/test-surface.ts";

const SIDE_FRAME = ".plugin-sidepanel iframe.plugin-webview__frame";

/** The app's `--color-primary-bg` as a resolved rgb() string, read in the main window. */
async function appPrimaryBg(): Promise<string> {
  return browser.execute(() => {
    const probe = document.createElement("div");
    probe.style.backgroundColor = "var(--color-primary-bg)";
    document.body.append(probe);
    const resolved = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return resolved;
  });
}

/** Runs `read` inside the side panel's page and always returns to the main window. */
async function inFrame<T>(read: () => Promise<T>): Promise<T> {
  const frame = $(SIDE_FRAME);
  await frame.waitForExist({ timeout: 15_000, timeoutMsg: "the side panel page never opened" });
  await browser.switchFrame(frame);
  try {
    return await read();
  } finally {
    await browser.switchFrame(null);
  }
}

const rootVar = (name: string) =>
  browser.execute(
    (n: string) => getComputedStyle(document.documentElement).getPropertyValue(n).trim(),
    name,
  );
const rootTheme = () => browser.execute(() => document.documentElement.dataset.mumcordTheme ?? "");
const style = (selector: string, property: string) =>
  browser.execute(
    (sel: string, prop: string) => {
      const el = document.querySelector(sel);
      if (!el) return "missing";
      const cs = getComputedStyle(el) as unknown as Record<string, string>;
      return cs[prop] ?? "";
    },
    selector,
    property,
  );

/**
 * Waits for the page in the current frame. Read `document.title` in the frame: WebDriver's
 * getTitle always returns the top-level window's title, never the iframe's.
 */
async function waitForPage(title: string): Promise<void> {
  const frameTitle = () => browser.execute(() => document.title);
  await browser.waitUntil(async () => (await frameTitle()) === title, {
    timeout: 15_000,
    timeoutMsg: `the page "${title}" never loaded`,
  });
}

describe("plugins 1.1: UI kit and theme tokens for plugin pages (#691)", function () {
  this.timeout(30 * 60_000);

  before(async function () {
    this.timeout(20 * 60_000);
    await setUp();
  });

  after(async () => {
    await browser.switchFrame(null);
    await pluginenv.stopPluginFixtures();
  });

  it("a page that does not opt in gets the tokens but not the kit", async () => {
    await panelButton("Open side panel");
    // The app's mode follows the system by default, so compare with what the app shows.
    const appTheme = await browser.execute(() =>
      document.documentElement.dataset.theme === "light" ? "light" : "dark",
    );
    await inFrame(async () => {
      await waitForPage("Test Surface (side)");
      await browser.waitUntil(async () => (await rootVar("--mumcord-accent")) !== "", {
        timeout: 10_000,
        timeoutMsg: "--mumcord-accent was never set on the page",
      });
      expect(await rootTheme()).toBe(appTheme);
      const kitSheets = await browser.execute(
        () =>
          [...document.styleSheets].filter((s) => (s.href ?? "").includes("/.mumcord/")).length,
      );
      expect(kitSheets).toBe(0);
      expect(await style("button", "borderRadius")).not.toBe("9999px");
    });
  });

  it("the kit styles a plain HTML page like the app", async () => {
    await panelButton("Open UI kit page");
    const appBg = await appPrimaryBg();
    await inFrame(async () => {
      await waitForPage("Export (UI kit)");
      await browser.waitUntil(
        () =>
          browser.execute(() =>
            [...document.styleSheets].some((s) => (s.href ?? "").endsWith("/.mumcord/ui-kit-1.css")),
          ),
        { timeout: 10_000, timeoutMsg: "the UI kit stylesheet was never loaded" },
      );
      const rules = await browser.execute(() => {
        const sheet = [...document.styleSheets].find((s) => (s.href ?? "").includes("/.mumcord/"));
        try {
          return sheet?.cssRules.length ?? 0;
        } catch {
          return -1;
        }
      });
      expect(rules).not.toBe(0);

      await browser.waitUntil(async () => (await style("#export", "backgroundColor")) === appBg, {
        timeout: 10_000,
        timeoutMsg: `the primary button is not the app's --color-primary-bg (${appBg})`,
      });
      const radio = "input[type=radio]";
      const appearance = (await style(radio, "appearance")) || (await style(radio, "webkitAppearance"));
      expect(appearance).toBe("none");
      expect(await style(radio, "borderRadius")).toBe("50%");
      expect(await style("[role=switch]", "width")).toBe("40px");

      // Tab to Cancel: the kit's focus ring shows for keyboard focus.
      await $("#title").click();
      let focused = "";
      for (let i = 0; i < 15 && focused !== "cancel"; i++) {
        await browser.keys("Tab");
        focused = await browser.execute(() => document.activeElement?.id ?? "");
      }
      expect(focused).toBe("cancel");
      expect(await style("#cancel", "outlineStyle")).toBe("solid");
    });
  });

  it("a theme change reaches the open page live, without a reload", async () => {
    try {
      await inFrame(async () => {
        await browser.execute(() => {
          (window as unknown as { __kitMarker: number }).__kitMarker = 1;
        });
      });
      // Start from Dark, so switching to Light is a real change on a light system too.
      await pickThemeMode("Dark");
      await inFrame(() =>
        browser.waitUntil(async () => (await rootTheme()) === "dark", {
          timeout: 10_000,
          timeoutMsg: "data-mumcord-theme never became dark",
        }),
      );
      await pickThemeMode("Light");
      const appLight = await appPrimaryBg();
      await inFrame(async () => {
        await browser.waitUntil(async () => (await rootTheme()) === "light", {
          timeout: 10_000,
          timeoutMsg: "data-mumcord-theme never became light",
        });
        expect(await rootVar("--mumcord-color-scheme")).toBe("light");
        await browser.waitUntil(async () => (await style("#export", "backgroundColor")) === appLight, {
          timeout: 10_000,
          timeoutMsg: `the primary button did not follow the light theme (${appLight})`,
        });
        const marker = await browser.execute(
          () => (window as unknown as { __kitMarker?: number }).__kitMarker,
        );
        expect(marker).toBe(1);
      });
    } finally {
      await browser.switchFrame(null);
      await pickThemeMode("Follow system");
    }
  });
});
