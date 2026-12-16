import { browser, expect, $ } from "@wdio/globals";
import { app, testenv } from "../../helpers/index.ts";
import {
  addFirstServer,
  composer,
  finishWizard,
  joinChannel,
  selectChannel,
  sendText,
  sleep,
  waitMessage,
} from "../../helpers/chat-ui.ts";

// Issue #1111: with the chat at the newest message, opening or closing the reply or edit strip
// above the message field must not move the messages. The strip lies over the list's bottom edge;
// the list leaves room under the newest message so it can still be scrolled above the strip.
// Issue #1102: the formatting pill stays clear of the strip.
describe("chat: the reply and edit strip do not move the messages (#1111)", () => {
  const stamp = String(Date.now());
  const last = `strip-last-${stamp}`;

  /** Where the newest message is and how far the list is scrolled. */
  async function position(): Promise<{ top: number; scrollTop: number }> {
    return browser.execute(() => {
      const list = document.querySelector(".chat-list");
      const row = Array.from(document.querySelectorAll(".chat-list li.chat-message")).at(-1);
      return {
        top: row ? Math.round(row.getBoundingClientRect().top) : Number.NaN,
        scrollTop: list ? Math.round(list.scrollTop) : Number.NaN,
      };
    });
  }

  /** Focuses the message field first, as a person typing a reply has it focused. */
  async function focusedField(): Promise<void> {
    await composer().click();
    await settled();
  }

  /** Lets layout, resize observers and smooth scrolling settle. */
  async function settled(): Promise<void> {
    await sleep(600);
  }

  async function strip(): Promise<WebdriverIO.Element> {
    const element = await $(".chat-composer__reply");
    await element.waitForDisplayed({ timeout: 10_000 });
    return element;
  }

  async function stripGone(): Promise<void> {
    await $(".chat-composer__reply").waitForDisplayed({ reverse: true, timeout: 10_000 });
  }

  /** The newest message can be scrolled fully above the open strip; then back where it was. */
  async function newestClearsStrip(): Promise<void> {
    const gap = await browser.execute(() => {
      const list = document.querySelector(".chat-list");
      const row = Array.from(document.querySelectorAll(".chat-list li.chat-message")).at(-1);
      const bar = document.querySelector(".chat-composer__reply");
      if (!list || !row || !bar) return null;
      const before = list.scrollTop;
      list.scrollTop = list.scrollHeight;
      const result = bar.getBoundingClientRect().top - row.getBoundingClientRect().bottom;
      list.scrollTop = before;
      return result;
    });
    expect(gap).toBeGreaterThanOrEqual(0);
  }

  before(async () => {
    await testenv.up("v15");
    await app.restart({ freshProfile: true });
    await finishWizard("StripA");
    await addFirstServer(testenv.ports.v15);
    await joinChannel("Lobby");
    await selectChannel("Lobby");
    // Enough text that the list scrolls, in few messages: the server limits how fast one person
    // may send, and only confirmed messages offer Reply and Edit.
    const filler = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(8);
    for (let index = 0; index < 6; index++) {
      await sendText(`strip-${stamp}-${String(index)} ${filler}`);
      await sleep(1_100);
    }
    await sendText(last);
    await waitMessage(last);
    await browser.waitUntil(
      async () => browser.execute(() => !document.querySelector(".chat-message--pending")),
      { timeout: 15_000, timeoutMsg: "messages still waiting for the server" },
    );
    await settled();
  });

  it("focusing the message field keeps its height and the messages in place (#1123)", async () => {
    const barHeight = () =>
      browser.execute(() =>
        Math.round(document.querySelector(".chat-composer__bar")?.getBoundingClientRect().height ?? Number.NaN),
      );
    await browser.execute(() => {
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    });
    await settled();
    const before = await position();
    const height = await barHeight();
    await focusedField();
    expect(await barHeight()).toBe(height);
    expect(await position()).toEqual(before);
  });

  it("opens and closes the reply strip without moving the messages", async () => {
    await focusedField();
    const before = await position();
    // A script click: a WebDriver click scrolls the button into view first, which would move the
    // list by itself.
    const clicked = await browser.execute((text) => {
      const row = Array.from(document.querySelectorAll(".chat-list li.chat-message")).find((li) =>
        li.textContent.includes(text),
      );
      const button = row?.querySelector<HTMLButtonElement>("button[aria-label^='Reply to']");
      button?.click();
      return button !== undefined && button !== null;
    }, last);
    expect(clicked).toBe(true);
    await strip();
    await settled();
    expect(await position()).toEqual(before);
    await expect(composer()).toBeFocused();

    // The formatting pill is shown while the field has the focus and stays clear of the strip.
    const overlap = await browser.execute(() => {
      const pill = document.querySelector(".chat-format")?.getBoundingClientRect();
      const bar = document.querySelector(".chat-composer__reply")?.getBoundingClientRect();
      return pill && bar && pill.height > 0 ? pill.top - bar.bottom : null;
    });
    expect(overlap).toBeGreaterThanOrEqual(0);
    await newestClearsStrip();

    await browser.keys("Escape");
    await stripGone();
    await settled();
    expect(await position()).toEqual(before);
    await expect(composer()).toBeFocused();
  });

  it("opens and closes the edit strip without moving the messages", async () => {
    await focusedField();
    const before = await position();
    // The Up arrow in the empty field edits the last own message.
    await browser.keys("ArrowUp");
    await strip();
    await settled();
    expect(await position()).toEqual(before);
    await newestClearsStrip();

    await browser.keys("Escape");
    await stripGone();
    await settled();
    expect(await position()).toEqual(before);
  });
});
