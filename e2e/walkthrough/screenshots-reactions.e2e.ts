// Screenshots for spec 27 phase B and C (issue #991, AC-27.28), taken from the running client:
// reaction chips under messages (with "+N"), the who-reacted tooltip, the quick row with "More",
// the "View reactions" dialog and reactions in a private chat, each in dark and light.
// Three real clients (Alex = A, whose window is shot; Bea = B; Cleo = C) on the local test server
// in a private test environment, so every reaction comes from another running client.
//
// Not part of the suite (outside specs/). Run with your own test servers:
//   MUMCORD_PROJECT=reactions991 MUMCORD_PORT_BASE=42000 \
//     npm run e2e -- --spec e2e/walkthrough/screenshots-reactions.e2e.ts
import { $, $$, browser } from "@wdio/globals";
import { app, apps, testenv } from "../helpers/index.ts";
import {
  addFirstServer,
  composer,
  finishWizard,
  joinChannel,
  openMessagesOverview,
  pmRow,
  selectChannel,
  sendText,
  sleep,
  waitMessage,
} from "../helpers/chat-ui.ts";
import { personRow } from "../helpers/voice-ui.ts";
import { both } from "./shots.ts";

const ME = "Alex";
const BEA = "Bea";
const CLEO = "Cleo";

const RELEASE = "The 0.12 release goes out at noon. Please try the nightly build first.";
const LAN = "Packing list for the LAN party: who brings what?";
const CALL = "Who is joining the voice call at five?";
const PM_ASK = "Can you send me the link to the nightly build?";
const PM_ANSWER = "Sure, it is in the pinned message of Lobby.";

/** The message with `text`, by its body. */
function message(text: string) {
  return $(
    `//ol[contains(@class,'chat-list__items')]/li[.//*[contains(@class,'chat-message__body')][contains(.,'${text}')]]`,
  );
}

/** Opens the message's context menu with a script event, not a WebDriver right-click. */
async function openMenu(text: string): Promise<void> {
  const item = await message(text);
  await item.scrollIntoView({ block: "center" });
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
  }, item);
}

async function openQuickRow(text: string): Promise<void> {
  await openMenu(text);
  await $('[role="menuitem"]=Add reaction').click();
  await $(".reaction-quick").waitForDisplayed();
}

/** Reacts to the message `text` with the first picker result for `query`, through "More". */
async function react(text: string, query: string): Promise<void> {
  await openQuickRow(text);
  await $("button[aria-label='More reactions']").click();
  const search = $(".reaction-picker .emoji-picker__search");
  await search.waitForDisplayed();
  await search.addValue(query);
  await browser.waitUntil(
    async () => (await $$(".reaction-picker .emoji-picker__cell").length) > 0,
    {
      timeout: 10_000,
      timeoutMsg: `no emoji found for "${query}"`,
    },
  );
  const cell = (await $$(".reaction-picker .emoji-picker__cell"))[0];
  await browser.execute((el: HTMLElement) => {
    el.click();
  }, cell);
  await $(".reaction-picker").waitForExist({ reverse: true, timeout: 10_000 });
  await sleep(500);
}

async function chipCount(text: string): Promise<number> {
  return (
    await message(text).$$(".reaction-chip:not(.reaction-chip--add):not(.reaction-chip--more)")
  ).length;
}

async function waitChips(text: string, count: number): Promise<void> {
  await browser.waitUntil(async () => (await chipCount(text)) >= count, {
    timeout: 20_000,
    timeoutMsg: `${String(count)} reaction chips never showed under "${text}"`,
  });
}

async function connect(name: string): Promise<void> {
  await finishWizard(name);
  await addFirstServer(testenv.ports.v15);
  await joinChannel("Lobby");
  await selectChannel("Lobby");
}

/**
 * Sends `text` by setting the field's value directly: typing it through the keyboard lost the
 * capitals and punctuation in the private chat (a Shift key left over from a right-click).
 */
async function sendWhole(text: string): Promise<void> {
  const box = composer();
  await box.waitForEnabled();
  await box.click();
  await browser.execute((value: string) => {
    const field = document.querySelector<HTMLTextAreaElement>("textarea[aria-label^='Message']");
    if (!field) throw new Error("no composer");
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(
      field,
      value,
    );
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }, text);
  await browser.keys("Enter");
}

/** Takes the pointer away so no tooltip stays in a picture. */
async function parkPointer(): Promise<void> {
  await browser.action("pointer").move({ x: 24, y: 600 }).perform();
  await sleep(300);
}

describe("reactions screenshots (issue #991)", function () {
  this.timeout(40 * 60_000);
  this.bail(true);

  before(async function () {
    this.timeout(20 * 60_000);
    await testenv.up("v15");
    await app.restart({ freshProfile: true });
    await browser.setWindowSize(1200, 800);
    await connect(ME);
    await apps.startB();
    await apps.onB(() => connect(BEA));
    await apps.startC();
    await apps.onC(() => connect(CLEO));
  });

  it("gets the conversation and the reactions in place", async () => {
    await apps.onB(() => sendText(RELEASE));
    await waitMessage("0.12 release");
    await apps.onC(() => sendText(LAN));
    await waitMessage("LAN party");
    await apps.onB(() => sendText(CALL));
    await waitMessage("voice call");

    await react(RELEASE, "tada");
    await react(RELEASE, "rocket");
    await apps.onB(async () => {
      await react(RELEASE, "tada");
      await react(RELEASE, "thumbs up");
    });
    await apps.onC(async () => {
      await react(RELEASE, "tada");
      await react(RELEASE, "thumbs up");
      await react(RELEASE, "red heart");
    });
    await waitChips(RELEASE, 4);

    for (const query of [
      "pizza",
      "fire",
      "eyes",
      "clapping hands",
      "grinning",
      "folded hands",
      "100",
      "coffee",
      "cake",
      "beer",
    ]) {
      await react(LAN, query);
    }
    await apps.onB(async () => {
      await react(LAN, "taco");
      await react(LAN, "cookie");
    });
    await waitChips(LAN, 10);
    await browser.waitUntil(async () => await message(LAN).$(".reaction-chip--more").isExisting(), {
      timeout: 20_000,
      timeoutMsg: 'no "+N" chip under the packing list',
    });
  });

  it("shoots the chips with +N", async () => {
    await both("reactions-chips", async () => {
      await selectChannel("Lobby");
      await message(CALL).scrollIntoView({ block: "end" });
      await parkPointer();
    });
  });

  it("shoots the who-reacted tooltip", async () => {
    await both("reactions-tooltip", async () => {
      await selectChannel("Lobby");
      await message(RELEASE).scrollIntoView({ block: "center" });
      const chip = (await message(RELEASE).$$(".reaction-chip"))[0];
      await browser.action("pointer").move({ origin: chip }).perform();
      await $(".reaction-tooltip").waitForDisplayed({ timeout: 10_000 });
    });
  });

  it("shoots the quick row with More", async () => {
    await both("reactions-quick-row", async () => {
      await selectChannel("Lobby");
      await openQuickRow(CALL);
      await parkPointer();
    });
  });

  it("shoots the View reactions dialog", async () => {
    await both("reactions-dialog", async () => {
      await selectChannel("Lobby");
      await openMenu(RELEASE);
      await $('[role="menuitem"]=View reactions').click();
      await $(".reactions-dialog").waitForDisplayed();
      await parkPointer();
    });
  });

  it("sets up reactions in a private chat", async () => {
    await browser.keys("Escape");
    // A private chat with a Mumcord user starts with a chat request that Bea accepts (#141).
    await personRow(BEA).click({ button: "right" });
    await $("//*[@role='menuitem'][normalize-space()='Send message']").click();
    await $(
      `//*[normalize-space()='Chat request to ${BEA}']/ancestor::*[.//button[normalize-space()='Send']][1]//button[normalize-space()='Send']`,
    ).click();
    await apps.onB(async () => {
      const requests = $("[data-testid='message-requests-entry']");
      await requests.waitForClickable({ timeout: 30_000 });
      await requests.click();
      await $("[data-testid='request-accept']").click();
      await requests.waitForExist({ reverse: true, timeout: 15_000 });
    });
    await personRow(BEA).click({ button: "right" });
    await $("//*[@role='menuitem'][normalize-space()='Send message']").click();
    await composer().waitForDisplayed({ timeout: 15_000 });
    // The pointer still rests on Bea's row, which keeps a profile preview open over the field.
    await parkPointer();
    await browser.keys("Escape");
    await sleep(500);
    await sendWhole(PM_ASK);
    await apps.onB(async () => {
      await openMessagesOverview();
      await pmRow(ME).waitForDisplayed({ timeout: 15_000 });
      await pmRow(ME).click();
      await waitMessage(PM_ASK);
      await sendWhole(PM_ANSWER);
      await react(PM_ASK, "thumbs up");
    });
    await waitMessage(PM_ANSWER);
    await react(PM_ANSWER, "tada");
    await react(PM_ANSWER, "red heart");
    await waitChips(PM_ASK, 1);
    await waitChips(PM_ANSWER, 2);
  });

  it("shoots reactions in the private chat", async () => {
    await both("reactions-private", async () => {
      await parkPointer();
    });
  });
});
