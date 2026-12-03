// AC-24.1 – AC-24.8, AC-24.10, AC-24.15 and AC-24.17 (spec 24 §11, issue #867): menu entries a
// server announces ("context actions"). The local v15 has Ice switched on and the ctxactions test
// script (testenv/ctxactions) plays the admin's script: it announces "Show stats" (person),
// "Start trivia round" (channel), "Show server rules" (server) and "Ping" (all three) to every
// user who connects and records each click. A mumbot script bot is the other person.
// The click limit, the 30-entry limit and the update flood are covered by the engine's live
// tests (crates/engine/tests/live_context_actions.rs).
//
//   npm run e2e -- --spec e2e/specs/servers/context-actions.e2e.ts
import { $, browser, expect } from "@wdio/globals";
import { testenv } from "../../helpers/index.ts";
import * as ctx from "../../helpers/ctxactions.ts";
import { channelName, finishWizard, ScriptBot } from "../../helpers/chat-ui.ts";
import { personRow } from "../../helpers/voice-ui.ts";
import {
  button,
  dialogTitle,
  fill,
  menuItem,
  openServerMenu,
  serverButton,
  waitServerStatus,
} from "../../helpers/servers-ui.ts";

const USER = "CtxQA";
const OTHER = "CtxBot";
const SERVER = "Ctx";

const openMenu = () => $("//div[@role='menu']");
const group = () => $("//div[@role='menu']//div[@role='group'][starts-with(@aria-label,'Server actions from')]");

/** Labels of the server's entries in the open menu, in order. */
async function groupLabels(): Promise<string[]> {
  if (!(await group().isExisting())) return [];
  return browser.execute(() =>
    Array.from(
      document.querySelectorAll<HTMLElement>(
        "[role='menu'] [role='group'][aria-label^='Server actions from'] [role='menuitem']",
      ),
    ).map((item) => item.textContent),
  );
}

/** All item labels of the open menu, in order. */
async function itemLabels(): Promise<string[]> {
  return browser.execute(() =>
    Array.from(document.querySelectorAll<HTMLElement>("[role='menu'] [role='menuitem']")).map(
      (item) => item.textContent.trim(),
    ),
  );
}

/** A right-click by script event (a WebDriver right-click breaks typing later, see servers-ui). */
async function contextMenuOn(element: ReturnType<typeof $>): Promise<void> {
  await element.waitForDisplayed({ timeout: 15_000 });
  const target = await element.getElement();
  await browser.execute((el: HTMLElement) => {
    const box = el.getBoundingClientRect();
    el.dispatchEvent(
      new MouseEvent("contextmenu", {
        bubbles: true,
        cancelable: true,
        button: 2,
        clientX: box.left + 8,
        clientY: box.top + 4,
      }),
    );
  }, target as unknown as HTMLElement);
  await openMenu().waitForDisplayed({ timeout: 10_000 });
}

async function closeMenu(): Promise<void> {
  await browser.keys("Escape");
  await openMenu().waitForExist({ reverse: true, timeout: 5_000 });
}

async function clickEntry(label: string): Promise<void> {
  const item = $(`//div[@role='menu']//div[@role='group']//button[normalize-space()='${label}']`);
  await item.waitForClickable({ timeout: 10_000 });
  await item.click();
  await openMenu().waitForExist({ reverse: true, timeout: 5_000 });
}

async function waitClicks(count: number): Promise<ctx.Click[]> {
  let seen: ctx.Click[] = [];
  await browser.waitUntil(
    async () => {
      seen = await ctx.clicks();
      return seen.length >= count;
    },
    { timeout: 10_000, timeoutMsg: `the script did not record ${String(count)} clicks` },
  );
  return seen;
}

async function waitDisconnected(): Promise<void> {
  await browser.waitUntil(
    async () => ((await serverButton(SERVER).getAttribute("aria-label")) ?? "") === SERVER,
    { timeout: 20_000, timeoutMsg: "the server never showed as disconnected" },
  );
}

async function expectToast(text: string): Promise<void> {
  await browser.waitUntil(
    async () =>
      (
        await browser.execute(() =>
          Array.from(document.querySelectorAll(".toast__text")).map((t) => t.textContent),
        )
      ).includes(text),
    { timeout: 10_000, timeoutMsg: `no toast "${text}"` },
  );
}

describe("server-defined actions in menus (AC-24.1 – AC-24.17)", function () {
  this.bail(true);

  let other: ScriptBot | undefined;

  before(async () => {
    await testenv.reset("v15");
    await ctx.start();
    await finishWizard(USER);
    await $("button[aria-label='Add a server']").waitForDisplayed({ timeout: 30_000 });
    await $('button[aria-label="Add a server"]').click();
    await dialogTitle("Add a server").waitForDisplayed();
    await fill("Address", "127.0.0.1");
    await fill("Port", String(testenv.ports.v15));
    await fill("Name in the server bar", SERVER);
    await fill("Your name on this server", USER);
    await button("Add server").click();
    await serverButton(SERVER).waitForDisplayed();
    await serverButton(SERVER).click();
    const trust = $("//button[.='Trust and connect']");
    if (await trust.waitForDisplayed({ timeout: 15_000 }).catch(() => false)) await trust.click();
    await waitServerStatus(SERVER, "connected");
    await channelName("Lobby").waitForDisplayed({ timeout: 15_000 });
    other = new ScriptBot({ name: OTHER, port: testenv.ports.v15 });
    await other.connected();
    await personRow(OTHER).waitForDisplayed({ timeout: 15_000 });
    await ctx.clearClicks();
  });

  after(async () => {
    other?.stop();
    await ctx.stop().catch(() => undefined);
  });

  it("AC-24.3: the server menu lists its entries before Remove, which stays last", async () => {
    await openServerMenu(SERVER);
    expect(await group().getAttribute("aria-label")).toBe(`Server actions from ${SERVER}`);
    expect(await groupLabels()).toEqual(["Show server rules", "Ping"]);
    const items = await itemLabels();
    expect(items.slice(-3)).toEqual(["Show server rules", "Ping", "Remove server"]);
    await closeMenu();
  });

  it("AC-24.1, AC-24.4: the person menu of another person; a click reaches the script and its reply shows", async () => {
    await contextMenuOn(personRow(OTHER));
    expect(await groupLabels()).toEqual(["Show stats", "Ping"]);
    const items = await itemLabels();
    expect(items.slice(-2)).toEqual(["Show stats", "Ping"]);
    await clickEntry("Show stats");
    await expectToast("Sent to server");
    const [click] = await waitClicks(1);
    expect(click).toMatchObject({
      action: "showstats",
      user: USER,
      session: await ctx.sessionOf(OTHER),
      channel: -1,
    });
    // The script answers without sender, to the user's session: the open chat shows it as
    // from "Server" (FR-24.22, FR-24.23).
    const reply = `Context action showstats received (session ${String(click.session)}, channel -1)`;
    await browser.waitUntil(
      async () =>
        browser.execute(
          (text: string) =>
            Array.from(document.querySelectorAll(".chat-message__content")).some(
              (item) =>
                item.querySelector(".chat-message__sender--server")?.textContent.trim() ===
                  "Server" &&
                item.querySelector(".chat-message__body")?.textContent.includes(text) === true,
            ),
          reply,
        ),
      { timeout: 15_000, timeoutMsg: "the script's reply did not appear as from Server" },
    );
  });

  it("AC-24.6: the own person menu has the entries too", async () => {
    await contextMenuOn(personRow(USER));
    expect(await groupLabels()).toEqual(["Show stats", "Ping"]);
    await clickEntry("Show stats");
    const clicks = await waitClicks(2);
    expect(clicks[1]).toMatchObject({ action: "showstats", session: await ctx.sessionOf(USER) });
  });

  it("AC-24.2, AC-24.5: channel menus, the root included; channel and server clicks", async () => {
    await contextMenuOn(channelName("Raid"));
    expect(await groupLabels()).toEqual(["Start trivia round", "Ping"]);
    await clickEntry("Start trivia round");
    const root = $("(//span[contains(@class,'tree-channel__name')])[1]");
    await contextMenuOn(root);
    expect(await groupLabels()).toEqual(["Start trivia round", "Ping"]);
    await closeMenu();
    await openServerMenu(SERVER);
    await clickEntry("Show server rules");
    const clicks = await waitClicks(4);
    expect(clicks[2]).toMatchObject({ action: "trivia", session: 0 });
    expect(clicks[2]?.channel).toBeGreaterThan(0);
    expect(clicks[3]).toMatchObject({ action: "rules", session: 0, channel: -1 });
  });

  it("AC-24.7, AC-24.8: entries change in the open menu without closing it", async () => {
    await contextMenuOn(personRow(OTHER));
    const stats = $("//div[@role='menu']//div[@role='group']//button[normalize-space()='Show stats']");
    await stats.waitForDisplayed();
    await browser.execute((el: HTMLElement) => {
      el.focus();
    }, (await stats.getElement()) as unknown as HTMLElement);
    await ctx.remove("showstats");
    await browser.waitUntil(async () => (await groupLabels()).join() === "Ping", {
      timeout: 10_000,
      timeoutMsg: "Show stats did not disappear",
    });
    expect(await openMenu().isDisplayed()).toBe(true);
    const focused = await browser.execute(() => document.activeElement?.textContent ?? "");
    expect(focused).toBe("Ping");

    const session = await ctx.sessionOf(USER);
    await ctx.add([{ action: "showstats", text: "Show statistics", context: 4 }], session);
    await browser.waitUntil(
      async () => (await groupLabels()).join() === "Ping,Show statistics",
      { timeout: 10_000, timeoutMsg: "the re-announced entry did not appear at the end" },
    );
    await ctx.remove("ping");
    await ctx.remove("showstats");
    await browser.waitUntil(async () => !(await group().isExisting()), {
      timeout: 10_000,
      timeoutMsg: "the heading stayed after the last entry went",
    });
    expect(await openMenu().isDisplayed()).toBe(true);
    await closeMenu();
  });

  it("AC-24.10: a label that looks like HTML is shown literally", async () => {
    const html = '<b>Bold</b> <a href="https://example.org">link</a>';
    await ctx.add([{ action: "html", text: html, context: 4 }], await ctx.sessionOf(USER));
    await contextMenuOn(personRow(OTHER));
    await browser.waitUntil(async () => (await groupLabels()).includes(html), {
      timeout: 10_000,
      timeoutMsg: "the HTML label did not appear as text",
    });
    const markup = await browser.execute(
      () =>
        document.querySelectorAll("[role='menu'] [role='group'] b, [role='menu'] [role='group'] a")
          .length,
    );
    expect(markup).toBe(0);
    await closeMenu();
  });

  it("AC-24.15, AC-24.17: entries go with the connection and need the script to come back", async () => {
    await openServerMenu(SERVER);
    await menuItem(SERVER, "Disconnect").click();
    await waitDisconnected();
    await openServerMenu(SERVER);
    expect(await group().isExisting()).toBe(false);
    await closeMenu();

    // The script announces again for the new session.
    await serverButton(SERVER).click();
    await waitServerStatus(SERVER, "connected");
    await openServerMenu(SERVER);
    await browser.waitUntil(async () => (await groupLabels()).join() === "Show server rules,Ping", {
      timeout: 10_000,
      timeoutMsg: "the script's entries did not come back after the reconnect",
    });
    await menuItem(SERVER, "Disconnect").click();
    await waitDisconnected();

    // Without the script nothing appears.
    await ctx.stop();
    await serverButton(SERVER).click();
    await waitServerStatus(SERVER, "connected");
    await openServerMenu(SERVER);
    expect(await group().isExisting()).toBe(false);
    await closeMenu();
    await contextMenuOn(personRow(USER));
    expect(await group().isExisting()).toBe(false);
    await closeMenu();
  });
});
