import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { browser, expect, $, $$ } from "@wdio/globals";
import { app, apps, testenv } from "../../helpers/index.ts";
import { artifactsDir, repoRoot } from "../../helpers/paths.ts";
import { runOk } from "../../helpers/run.ts";
import {
  addFirstServer,
  closeMessagesOverview,
  finishWizard,
  joinChannel,
  openMessagesOverview,
  readClipboard,
  reconnectSaved,
  ScriptBot,
  selectChannel,
  sendText,
  sleep,
  waitMessage,
} from "../../helpers/chat-ui.ts";
import { chooseLanguage } from "../app/flows.ts";

// Spec 27 phase A: the emoji picker, `:` suggestions and the bundled emoji pictures in chat
// messages (AC-27.1 … AC-27.7). The E2E image has no colour emoji font installed, so every emoji
// seen here is one of the bundled pictures (AC-27.7).

const ME = "EmojiA";
const PEER = "EmojiB";
const PEN_PAL = "EmojiPal";

const picker = () => $(".emoji-picker");
// By structure, not by label: some tests switch the UI language.
const field = () => $(".chat-composer textarea");
const emojiButton = () => $(".emoji-button > button");
const suggestions = () => $(".emoji-suggest");

/** Presses keys through X11: WebDriver's own key actions leave Shift stuck in the app. */
async function xkey(keys: string): Promise<void> {
  // Xvfb runs without a window manager: give the window the keyboard focus first (render-send.e2e.ts).
  const window = (await runOk("xdotool", ["search", "--onlyvisible", "--name", "^Mumcord$"])).stdout.split("\n")[0];
  if (!window) throw new Error("the Mumcord window was not found");
  await runOk("xdotool", ["windowfocus", "--sync", window]);
  await browser.waitUntil(() => browser.execute(() => document.hasFocus()), {
    timeoutMsg: "the page never got the keyboard focus",
  });
  await runOk("xdotool", ["key", keys]);
}

/**
 * Clicks an element with the real mouse, Shift held when asked (see render-send.e2e.ts). WebDriver's
 * own click scrolls the cell under the picker's sticky section heading first.
 */
async function realClick(el: WebdriverIO.Element, shift = false): Promise<void> {
  const { x, y } = await browser.execute((element) => {
    const box = element.getBoundingClientRect();
    return { x: Math.round(box.left + box.width / 2), y: Math.round(box.top + box.height / 2) };
  }, el);
  const window = (await runOk("xdotool", ["search", "--onlyvisible", "--name", "^Mumcord$"])).stdout
    .trim()
    .split("\n")[0];
  if (!window) throw new Error("the Mumcord window was not found");
  const geometry = (await runOk("xdotool", ["getwindowgeometry", "--shell", window])).stdout;
  const origin = (axis: "X" | "Y"): number =>
    Number(new RegExp(`^${axis}=(-?\\d+)$`, "m").exec(geometry)?.[1] ?? 0);
  if (shift) await runOk("xdotool", ["keydown", "shift"]);
  try {
    await runOk("xdotool", ["mousemove", "--sync", String(origin("X") + x), String(origin("Y") + y)]);
    await runOk("xdotool", ["click", "1"]);
  } finally {
    if (shift) await runOk("xdotool", ["keyup", "shift"]);
  }
}

async function fieldValue(): Promise<string> {
  return browser.execute(
    () => document.querySelector<HTMLTextAreaElement>(".chat-composer textarea")?.value ?? "",
  );
}

async function textOf(selector: string): Promise<string> {
  return browser.execute((sel: string) => document.querySelector(sel)?.textContent ?? "", selector);
}

async function clearField(): Promise<void> {
  await field().click();
  // WebDriver's clear does not reach React's state: set the value the way typing does.
  await browser.execute(() => {
    const box = document.querySelector<HTMLTextAreaElement>(".chat-composer textarea");
    if (!box) return;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(box, "");
    box.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await browser.waitUntil(async () => (await fieldValue()) === "");
}

async function openPicker(): Promise<void> {
  if (!(await picker().isExisting())) await emojiButton().click();
  await picker().waitForDisplayed();
}

/** The accessible name of the focused element and whether it is a grid cell. */
async function focusedCell(): Promise<{ cell: boolean; name: string }> {
  return browser.execute(() => {
    const el = document.activeElement;
    return { cell: el?.getAttribute("role") === "gridcell", name: el?.getAttribute("aria-label") ?? "" };
  });
}

/** Section headings of the picker grid, in order. */
async function headings(): Promise<string[]> {
  return browser.execute(() =>
    Array.from(document.querySelectorAll(".emoji-picker__heading"), (h) => h.textContent.trim()),
  );
}

/** Types `query` into the picker's search, replacing what is there (see clearField). */
async function searchFor(query: string): Promise<void> {
  await browser.execute(() => {
    const box = document.querySelector<HTMLInputElement>(".emoji-picker__search");
    if (!box) return;
    box.focus();
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(box, "");
    box.dispatchEvent(new Event("input", { bubbles: true }));
  });
  if (query !== "") await $(".emoji-picker__search").addValue(query);
}

/** Labels of the search results shown, in order. */
async function results(): Promise<string[]> {
  return browser.execute(() =>
    Array.from(document.querySelectorAll(".emoji-picker__cell"), (c) => c.getAttribute("aria-label") ?? ""),
  );
}

/** Waits until every bundled picture inside `selector` has loaded from the app's own assets. */
async function expectBundledPictures(selector: string): Promise<void> {
  await browser.waitUntil(
    () =>
      browser.execute((sel: string) => {
        const imgs = Array.from(document.querySelectorAll<HTMLImageElement>(`${sel} img.emoji`));
        return (
          imgs.length > 0 &&
          imgs.every((img) => img.complete && img.naturalWidth > 0 && new URL(img.src).pathname.startsWith("/emoji/"))
        );
      }, selector),
    { timeoutMsg: `bundled emoji pictures in ${selector} did not load` },
  );
}

/**
 * Switches the UI language from `from` to `code` through Quick settings → All settings → General,
 * finding the menu by the texts of the current language.
 */
async function switchLanguage(from: string, code: string, search: string): Promise<void> {
  const texts = JSON.parse(readFileSync(join(repoRoot, "ui/src/locales", from, "userpanel.json"), "utf8")) as {
    settings: string;
    quickSettings: { allSettings: string };
  };
  // Double quotes: Klingon texts contain apostrophes.
  await $(`button[aria-label="${texts.settings}"]`).click();
  const all = $(`//button[@role='menuitem'][contains(., "${texts.quickSettings.allSettings}")]`);
  await all.waitForClickable({ timeout: 10_000 });
  await all.click();
  await $(".settings__nav").waitForExist({ timeout: 15_000 });
  await $("[role='tab'][id$='-tab-general']").click();
  await chooseLanguage(code, search);
  await browser.waitUntil(async () => (await browser.execute(() => document.documentElement.lang)) === code, {
    timeoutMsg: `the app did not switch to ${code}`,
  });
  await browser.keys(["Escape"]);
  await $(".settings__nav").waitForExist({ reverse: true });
}

async function shot(name: string): Promise<void> {
  mkdirSync(artifactsDir, { recursive: true });
  await sleep(400);
  await browser.saveScreenshot(join(artifactsDir, `${name}.png`));
}

describe("chat: emoji picker, : suggestions and bundled emoji (spec 27 phase A)", () => {
  let penPal: ScriptBot | null = null;

  before(async () => {
    await testenv.up("v15");
    delete process.env.GTK_THEME;
    await app.restart({ freshProfile: true });
    await finishWizard(ME);
    await addFirstServer(testenv.ports.v15);
    await joinChannel("Lobby");
    await selectChannel("Lobby");
  });

  after(async () => {
    penPal?.stop();
    await apps.stopB();
    delete process.env.GTK_THEME;
  });

  it("AC-27.1 opens the picker with search, ten tabs, a 9-column grid, footer and skin tones", async () => {
    await clearField();
    await openPicker();
    await expect(emojiButton()).toHaveAttribute("aria-pressed", "true");
    // A new profile has no "Recently used" (AC-27.3), so nine of the ten tabs show.
    expect(await $$(".emoji-picker__tab").length).toBe(9);
    expect((await headings())[0]).toBe("Smileys & emotion");
    const columns = await browser.execute(
      () => document.querySelector(".emoji-picker__row")?.querySelectorAll("[role=gridcell]").length ?? 0,
    );
    expect(columns).toBe(9);
    expect(await $$(".emoji-picker__tone").length).toBe(6);
    // The picker opens upward, above the emoji button.
    const above = await browser.execute(() => {
      const p = document.querySelector(".emoji-picker")?.getBoundingClientRect();
      const b = document.querySelector(".emoji-button > button")?.getBoundingClientRect();
      return p !== undefined && b !== undefined && p.bottom <= b.top + 1;
    });
    expect(above).toBe(true);
    await expectBundledPictures(".emoji-picker");
    // Focus starts on the first emoji; the footer shows its name and shortcode.
    expect(await focusedCell()).toEqual({ cell: true, name: "grinning face" });
    // The footer preview is hidden from screen readers, so WebDriver reports no text for it.
    expect(await textOf(".emoji-picker__preview-code")).toBe(":grinning_face:");
  });

  it("AC-27.1 moves with the arrow keys and inserts at the caret with Enter", async () => {
    await browser.keys(["ArrowRight"]);
    expect((await focusedCell()).name).toBe("grinning face with big eyes");
    expect(await textOf(".emoji-picker__preview-name")).toBe("grinning face with big eyes");
    await browser.keys(["ArrowLeft"]);
    await browser.keys(["Enter"]);
    await picker().waitForExist({ reverse: true });
    expect(await fieldValue()).toBe("😀");
    expect(await browser.execute(() => document.activeElement?.tagName)).toBe("TEXTAREA");
  });

  it("AC-27.1 keeps the picker open with Shift+Enter and Shift+click, closes with Esc", async () => {
    await clearField();
    await openPicker();
    await browser.execute(() => {
      const log: string[] = [];
      (window as unknown as { emojiKeys: string[] }).emojiKeys = log;
      document.addEventListener(
        "keydown",
        (e) => {
          log.push(`${e.key}:${String(e.shiftKey)}:${document.activeElement?.className ?? ""}`);
        },
        true,
      );
    });
    await xkey("shift+Return");
    await sleep(300);
    if (!(await picker().isExisting())) {
      const keys = await browser.execute(() => (window as unknown as { emojiKeys: string[] }).emojiKeys);
      throw new Error(`Shift+Enter closed the picker; keys seen: ${keys.join(", ")}`);
    }
    expect(await fieldValue()).toBe("😀");
    await realClick(await $(".emoji-picker__cell[aria-label='grinning face with big eyes']"), true);
    await sleep(300);
    expect(await picker().isExisting()).toBe(true);
    expect(await fieldValue()).toBe("😀😃");
    await browser.keys(["Escape"]);
    await picker().waitForExist({ reverse: true });
    expect(await browser.execute(() => document.activeElement?.tagName)).toBe("TEXTAREA");
    // A plain click inserts and closes.
    await openPicker();
    // "Recently used" shows it too now: take the first.
    await realClick(await $$(".emoji-picker__cell[aria-label='grinning face']")[0]);
    await picker().waitForExist({ reverse: true });
    expect(await fieldValue()).toBe("😀😃😀");
  });

  it("AC-27.2 searches in English, and typing a letter in the grid moves to the search", async () => {
    await clearField();
    await openPicker();
    await browser.keys(["p", "a", "r", "t", "y"]);
    await browser.waitUntil(async () => (await results()).includes("party popper"), {
      timeoutMsg: "party did not find the party popper",
    });
    expect(await browser.execute(() => document.activeElement?.className)).toContain("emoji-picker__search");
    expect(await headings()).toEqual(["Search results"]);
    await searchFor("xyzzy");
    await expect($(".emoji-picker__empty")).toHaveText("No emoji found");
    // Esc clears the search first, then closes.
    await browser.keys(["Escape"]);
    // The earlier tests filled "Recently used", which now leads the grid.
    await browser.waitUntil(async () => (await headings())[0] === "Recently used", {
      timeoutMsg: "Esc did not clear the search",
    });
    await browser.keys(["Escape"]);
    await picker().waitForExist({ reverse: true });
  });

  it("AC-27.2 finds emoji by German names and still by English ones", async () => {
    await switchLanguage("en", "de", "German");
    await field().click();
    await openPicker();
    await searchFor("Daumen");
    await browser.waitUntil(async () => (await results()).includes("Daumen hoch"), {
      timeoutMsg: "Daumen did not find Daumen hoch",
    });
    await searchFor("thumbs");
    await browser.waitUntil(async () => (await results()).includes("Daumen hoch"), {
      timeoutMsg: "thumbs did not find 👍 in German",
    });
    await browser.keys(["Escape"]);
    await browser.keys(["Escape"]);
    await picker().waitForExist({ reverse: true });
  });

  it("AC-27.2 shows English names with the UI in Klingon", async () => {
    await switchLanguage("de", "tlh", "Klingon");
    await field().click();
    await openPicker();
    await searchFor("thumbs");
    await browser.waitUntil(async () => (await results()).includes("thumbs up"), {
      timeoutMsg: "Klingon did not show the English name",
    });
    await browser.keys(["Escape"]);
    await browser.keys(["Escape"]);
    await picker().waitForExist({ reverse: true });
    await switchLanguage("tlh", "en", "English");
  });

  it("AC-27.5 opens : suggestions only for a word starting with : and two letters", async () => {
    await clearField();
    await field().setValue("Nice work :t");
    await sleep(300);
    expect(await suggestions().isExisting()).toBe(false);
    await clearField();
    await field().setValue(":thu");
    await suggestions().waitForDisplayed();
    await expect($(".emoji-suggest [role=listbox]")).toHaveAttribute("aria-label", "Emoji matching :thu");
    const rows = await $$(".emoji-suggest [role=option]").length;
    expect(rows).toBeGreaterThan(0);
    expect(rows).toBeLessThanOrEqual(5);
    await expect($(".emoji-suggest [role=option][aria-selected=true] .emoji-suggest__code")).toHaveText(
      ":thumbs_up:",
    );
    await expectBundledPictures(".emoji-suggest");
    await browser.keys(["Tab"]);
    await suggestions().waitForExist({ reverse: true });
    expect(await fieldValue()).toBe("👍");
  });

  it("AC-27.5 Esc keeps :thu, and times, code and full shortcodes behave", async () => {
    await clearField();
    await field().setValue(":thu");
    await suggestions().waitForDisplayed();
    await browser.keys(["Escape"]);
    await suggestions().waitForExist({ reverse: true });
    expect(await fieldValue()).toBe(":thu");
    for (const text of ["meet at 10:30", "`:thumbs"]) {
      await clearField();
      await field().setValue(text);
      await sleep(300);
      expect(await suggestions().isExisting()).toBe(false);
    }
    await clearField();
    await field().setValue("Nice :thumbs_up: and :+1:");
    await browser.waitUntil(async () => (await fieldValue()) === "Nice 👍 and 👍", {
      timeoutMsg: `shortcodes were not replaced: ${await fieldValue()}`,
    });
    await clearField();
  });

  it("AC-27.3 puts an inserted emoji first in Recently used", async () => {
    await openPicker();
    await searchFor("pizza");
    await browser.waitUntil(async () => (await results()).includes("pizza"));
    await realClick(await $(".emoji-picker__cell[aria-label='pizza']"));
    await picker().waitForExist({ reverse: true });
    expect(await fieldValue()).toBe("🍕");
    await clearField();
    await openPicker();
    expect((await headings())[0]).toBe("Recently used");
    expect((await results())[0]).toBe("pizza");
    expect(await $$(".emoji-picker__tab").length).toBe(10);
    await browser.keys(["Escape"]);
    await picker().waitForExist({ reverse: true });
  });

  it("AC-27.4 the medium skin tone changes 👍 in the grid and the suggestions", async () => {
    await openPicker();
    await $(".emoji-picker__tone[aria-label='medium skin tone']").click();
    await expect($(".emoji-picker__tone[aria-label='medium skin tone']")).toHaveAttribute("aria-checked", "true");
    await searchFor("thumbs up");
    await browser.waitUntil(async () => (await results()).includes("thumbs up: medium skin tone"), {
      timeoutMsg: "the grid did not apply the medium tone",
    });
    await browser.keys(["Escape"]);
    await browser.keys(["Escape"]);
    await picker().waitForExist({ reverse: true });
    await clearField();
    await field().setValue(":thu");
    await suggestions().waitForDisplayed();
    await browser.keys(["Enter"]);
    await suggestions().waitForExist({ reverse: true });
    expect(await fieldValue()).toBe("👍🏽");
    await clearField();
  });

  it("AC-27.3 and AC-27.4 keep Recently used and the skin tone after a restart", async () => {
    await app.quitCleanly();
    await app.restart();
    await reconnectSaved();
    await joinChannel("Lobby");
    await selectChannel("Lobby");
    await field().click();
    await openPicker();
    expect((await headings())[0]).toBe("Recently used");
    expect(await results()).toContain("pizza");
    await expect($(".emoji-picker__tone[aria-label='medium skin tone']")).toHaveAttribute("aria-checked", "true");
    // Back to no tone for the rest of the spec and the screenshots.
    await $(".emoji-picker__tone[aria-label='No skin tone']").click();
    await browser.keys(["Escape"]);
    await picker().waitForExist({ reverse: true });
  });

  it("AC-27.6 draws 🎉 as the bundled picture on A and B, in a reply header, and copies it as text", async () => {
    const listener = new ScriptBot({ name: "EmojiClassic" });
    await listener.connected();
    await listener.run("join Lobby");
    await apps.startB();
    await apps.onB(async () => {
      await finishWizard(PEER);
      await addFirstServer(testenv.ports.v15);
      await joinChannel("Lobby");
      await selectChannel("Lobby");
    });
    try {
      await clearField();
      await sendText("Patch 0.12 is out! :tada:");
      // The original Mumble client gets the character itself.
      const got = await listener.run('expect message --channel Lobby --contains "Patch 0.12"');
      expect(got).toContain("Patch 0.12 is out! 🎉");
    } finally {
      listener.stop();
    }
    await waitMessage("Patch 0.12 is out!");
    const last = ".chat-list__items > li:last-child .chat-message__body";
    await expectBundledPictures(last);
    expect(
      await browser.execute((sel: string) => document.querySelector(`${sel} img.emoji`)?.getAttribute("src"), last),
    ).toBe("/emoji/1f389.webp");

    await apps.onB(async () => {
      await waitMessage("Patch 0.12 is out!");
      await expectBundledPictures(last);
      // Copying the message gives the character, not a picture name (FR-27.22).
      await browser.execute((sel: string) => {
        const body = document.querySelector(sel);
        if (!body) return;
        const range = document.createRange();
        range.selectNodeContents(body);
        window.getSelection()?.removeAllRanges();
        window.getSelection()?.addRange(range);
        // A script contextmenu event, not a WebDriver right-click (see render-send.e2e.ts).
        const item = body.closest("li");
        const box = item?.getBoundingClientRect();
        item?.dispatchEvent(
          new MouseEvent("contextmenu", {
            bubbles: true,
            cancelable: true,
            button: 2,
            clientX: (box?.left ?? 0) + 8,
            clientY: (box?.top ?? 0) + 8,
          }),
        );
      }, last);
      await $('[role="menuitem"]=Copy').click();
      await browser.waitUntil(async () => (await readClipboard("text")).includes("Patch 0.12 is out! 🎉"), {
        timeoutMsg: "the copied message did not carry the 🎉 character",
      });
      // B replies: the reply header quotes the 🎉 as the bundled picture.
      await browser.execute(() => {
        const items = document.querySelectorAll(".chat-list__items > li");
        items[items.length - 1].querySelector<HTMLButtonElement>(".chat-message__action[aria-label^='Reply']")?.click();
      });
      await sendText("Great news");
    });
    await waitMessage("Great news");
    await expectBundledPictures(".chat-list__items > li:last-child .chat-reply");
    await apps.onB(() => expectBundledPictures(".chat-list__items > li:last-child .chat-reply"));
  });

  it("AC-27.6 shows the 🎉 as the bundled picture in the private chat list preview", async () => {
    penPal = new ScriptBot({ name: PEN_PAL });
    await penPal.connected();
    await penPal.run(`pm ${ME} "Release party 🎉"`);
    await openMessagesOverview();
    await browser.waitUntil(
      () =>
        browser.execute(() =>
          Array.from(document.querySelectorAll(".pm-row__preview")).some((p) => p.textContent.includes("Release party")),
        ),
      { timeout: 15_000, timeoutMsg: "the private message did not reach the overview" },
    );
    await expectBundledPictures(".pm-row__preview");
    await closeMessagesOverview();
    await selectChannel("Lobby");
  });

  it("#1110 opens both pickers at the bottom of the chat without moving the messages", async () => {
    // Enough text that the list scrolls, in few messages: the server limits how fast one person
    // may send (reply-strip.e2e.ts).
    const stamp = String(Date.now());
    const filler = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(8);
    for (let i = 0; i < 6; i++) {
      await sendText(`fill ${String(i)} ${stamp} ${filler}`);
      await sleep(1_100);
    }
    const newest = `newest ${stamp}`;
    await sendText(newest);
    await waitMessage(newest);
    // Only messages the server confirmed offer reactions.
    await browser.waitUntil(
      async () => browser.execute(() => !document.querySelector(".chat-message--pending")),
      { timeout: 15_000, timeoutMsg: "messages still waiting for the server" },
    );
    await field().click();
    await sleep(600);
    /** Where the newest message is and how the list is scrolled. */
    const position = () =>
      browser.execute(() => {
        const list = document.querySelector(".chat-list");
        const row = Array.from(document.querySelectorAll(".chat-list li.chat-message")).at(-1);
        return {
          top: row ? Math.round(row.getBoundingClientRect().top) : Number.NaN,
          scrollTop: list ? Math.round(list.scrollTop) : Number.NaN,
          scrollHeight: list ? Math.round(list.scrollHeight) : Number.NaN,
        };
      });
    /** The picker lies fully inside the window. */
    const inside = (selector: string) =>
      browser.execute((sel) => {
        const box = document.querySelector(sel)?.getBoundingClientRect();
        return (
          box !== undefined &&
          box.top >= 0 &&
          box.left >= 0 &&
          box.bottom <= window.innerHeight &&
          box.right <= window.innerWidth
        );
      }, selector);
    const before = await position();

    await openPicker();
    await sleep(600);
    expect(await position()).toEqual(before);
    expect(await inside(".emoji-button__popover")).toBe(true);
    await browser.keys(["Escape"]);
    await picker().waitForExist({ reverse: true });
    expect(await position()).toEqual(before);

    // The reaction picker from "More" in the quick row of the newest message.
    const row = Array.from(await $$(".chat-list li.chat-message")).at(-1);
    if (!row) throw new Error("no message in the list");
    await browser.execute((el: HTMLElement) => {
      const box = el.getBoundingClientRect();
      el.dispatchEvent(
        new MouseEvent("contextmenu", {
          bubbles: true,
          cancelable: true,
          button: 2,
          clientX: box.left + 24,
          clientY: box.top + 12,
        }),
      );
    }, row);
    await $('[role="menuitem"]=Add reaction').click();
    await $(".reaction-quick").waitForDisplayed();
    await $("button[aria-label='More reactions']").click();
    await $(".reaction-picker .emoji-picker__search").waitForDisplayed();
    await sleep(600);
    expect(await position()).toEqual(before);
    expect(await inside(".reaction-picker")).toBe(true);
    await browser.keys(["Escape"]);
    await $(".reaction-picker").waitForExist({ reverse: true });
    expect(await position()).toEqual(before);
  });

  it("#1100 keeps the pickers fully visible over the side panel in the narrowest window", async () => {
    const size = await browser.getWindowSize();
    // The narrowest window the app allows (minWidth in tauri.conf.json), Activity column open.
    await browser.setWindowSize(800, 700);
    try {
      await $(".activity-tabs").waitForDisplayed({ timeout: 15_000 });
      /**
       * The picker lies inside the window, and at its corners and centre the topmost element is
       * the picker itself: nothing (the side panel above all) covers any part of it.
       */
      const visible = (selector: string) =>
        browser.execute((sel) => {
          const picker = document.querySelector(sel);
          const panel = document.querySelector(".activity-tabs")?.getBoundingClientRect();
          if (!picker || !panel) return { inside: false, covered: ["missing"], overPanel: false };
          const box = picker.getBoundingClientRect();
          const inside =
            box.top >= 0 &&
            box.left >= 0 &&
            box.bottom <= window.innerHeight &&
            box.right <= window.innerWidth;
          const points: [number, number][] = [
            [box.left + 2, box.top + 2],
            [box.right - 2, box.top + 2],
            [box.left + 2, box.bottom - 2],
            [box.right - 2, box.bottom - 2],
            [(box.left + box.right) / 2, (box.top + box.bottom) / 2],
          ];
          const covered = points
            .filter(([x, y]) => {
              const top = document.elementFromPoint(x, y);
              return !top || !picker.contains(top);
            })
            .map(([x, y]) => `${String(Math.round(x))},${String(Math.round(y))}`);
          return { inside, covered, overPanel: box.right > panel.left };
        }, selector);
      const fine = { inside: true, covered: [] as string[] };

      // The reaction picker from "More" in the quick row: it opens at the right end of the
      // message, right next to the side panel.
      const row = Array.from(await $$(".chat-list li.chat-message")).at(-1);
      if (!row) throw new Error("no message in the list");
      await browser.execute((el: HTMLElement) => {
        const box = el.getBoundingClientRect();
        el.dispatchEvent(
          new MouseEvent("contextmenu", {
            bubbles: true,
            cancelable: true,
            button: 2,
            clientX: box.left + 24,
            clientY: box.top + 12,
          }),
        );
      }, row);
      await $('[role="menuitem"]=Add reaction').click();
      await $(".reaction-quick").waitForDisplayed();
      await $("button[aria-label='More reactions']").click();
      await $(".reaction-picker .emoji-picker__search").waitForDisplayed();
      await sleep(600);
      expect(await visible(".reaction-picker")).toMatchObject(fine);

      // Reacting adds the "+" chip under the message, which opens the same picker.
      await $$(".reaction-picker .emoji-picker__cell")[0].click();
      await $(".reaction-picker").waitForExist({ reverse: true });
      // The chip is transparent until the message is hovered, so it never counts as displayed.
      await browser.waitUntil(
        () =>
          browser.execute(() => {
            const row = Array.from(document.querySelectorAll(".chat-list li.chat-message")).at(-1);
            const add = row?.querySelector<HTMLButtonElement>(".reaction-chip--add");
            add?.click();
            return add !== undefined && add !== null;
          }),
        { timeout: 15_000, timeoutMsg: "the + chip never appeared under the message" },
      );
      await $(".reaction-picker .emoji-picker__search").waitForDisplayed();
      await sleep(600);
      expect(await visible(".reaction-picker")).toMatchObject(fine);
      await browser.keys(["Escape"]);
      await $(".reaction-picker").waitForExist({ reverse: true });

      // The picker of the message field.
      await field().click();
      await openPicker();
      await sleep(600);
      expect(await visible(".emoji-button__popover")).toMatchObject(fine);
      await browser.keys(["Escape"]);
      await picker().waitForExist({ reverse: true });
    } finally {
      await browser.setWindowSize(size.width, size.height);
    }
  });

  for (const theme of ["light", "dark"] as const) {
    it(`takes the ${theme} screenshots of the picker, the suggestions and a message`, async () => {
      if (theme === "dark") {
        process.env.GTK_THEME = "Adwaita:dark";
        await app.quitCleanly();
        await app.restart();
        await reconnectSaved();
        await joinChannel("Lobby");
    await joinChannel("Lobby");
        await selectChannel("Lobby");
      }
      await browser.waitUntil(async () => (await browser.execute(() => document.documentElement.dataset.theme)) === theme);
      await waitMessage("Great news");
      await expectBundledPictures(".chat-list__items");
      await shot(`emoji-message-${theme}`);
      await field().click();
      await openPicker();
      await expectBundledPictures(".emoji-picker");
      await shot(`emoji-picker-${theme}`);
      await browser.keys(["Escape"]);
      await picker().waitForExist({ reverse: true });
      await clearField();
      await field().setValue(":thu");
      await suggestions().waitForDisplayed();
      await expectBundledPictures(".emoji-suggest");
      await shot(`emoji-suggestions-${theme}`);
      await browser.keys(["Escape"]);
      await clearField();
    });
  }
});
