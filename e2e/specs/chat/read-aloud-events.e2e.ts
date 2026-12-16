// Read aloud, events and the reading state (spec 22 Phase B, AC-22.14, AC-22.18, AC-22.19 and
// AC-22.23 for events). The fake speech backend "speaks" each line for a few seconds, so the
// queue, the pill and the hotkey can be watched while something is being read. Screen shares,
// watch parties, server broadcasts and kicks have no test-bot command; their phrases and switches
// are covered by the UI unit tests (readEvents.test.ts).
import { spawn, type ChildProcess } from "node:child_process";
import { join } from "node:path";
import { $, $$, browser, expect } from "@wdio/globals";
import { app, bot, repoRoot, testenv } from "../../helpers/index.ts";
import { recordAnnouncements, announcements } from "../../helpers/camera.ts";
import {
  addFirstServer,
  finishWizard,
  joinChannel,
  ScriptBot,
  sleep,
  USER,
  waitMessage,
} from "../../helpers/chat-ui.ts";
import { run } from "../../helpers/run.ts";
import { openSettingsAdvanced, openSettingsGroup } from "../../helpers/settings-ui.ts";
import {
  FakeSpeech,
  openReadAloudCard,
  readAloudOn,
  setReadAloud,
  setReadAloudCheck,
} from "../../helpers/read-aloud.ts";

const SPEAK_MS = 4_000;
const speech = new FakeSpeech("events");

function noticeToast() {
  return $(
    "//section[@aria-label='Notifications']//button[contains(@class,'toast__open')][.//span[contains(@class,'toast__title') and normalize-space(.)='Read aloud']]",
  );
}

function messageRow(text: string) {
  return $(`//li[contains(@class,'chat-message')][.//*[contains(normalize-space(.), "${text}")]]`);
}

function pill() {
  return $(".reading-pill");
}

const xdo = async (...args: string[]) => (await run("xdotool", args)).stdout.trim();

/** Closes the toasts, so none covers the chat or the settings. */
async function closeToasts(): Promise<void> {
  for (const close of await $$("//section[@aria-label='Notifications']//button[contains(@class,'toast__close')]")) {
    await close.click().catch(() => undefined);
  }
}

/** Waits until nothing is spoken any more (the queue ran empty). */
async function settle(): Promise<void> {
  await speech.expectSilence(SPEAK_MS + 1_500).catch(async () => {
    await sleep(SPEAK_MS * 6);
  });
}

describe("read aloud: events, pill and hotkey (spec 22, AC-22.14, 18, 19, 23)", () => {
  let alex: ScriptBot;

  before(async () => {
    await testenv.up("v15");
    await app.restart({ freshProfile: true, env: speech.env(SPEAK_MS) });
    await finishWizard();
    await addFirstServer(testenv.ports.v15);
    await joinChannel("Lobby");
    alex = new ScriptBot({ name: "Alex" });
    await alex.connected();
    await alex.run("join Lobby");
  });

  after(() => {
    alex.stop();
  });

  it("says once how to stop it when turned on, with the default key (AC-22.19)", async () => {
    await readAloudOn();
    await noticeToast().waitForDisplayed({ timeout: 10_000 });
    expect(await noticeToast().getProperty("textContent")).toContain(
      "Stop it any time with Ctrl+Shift+S while Mumcord is in front.",
    );
    await closeToasts();
  });

  it("reads joins and leaves of the own channel only (AC-22.14)", async () => {
    speech.clear();
    const mara = new ScriptBot({ name: "Mara" });
    try {
      await mara.connected();
      await mara.run("join Lobby");
      await speech.waitFor("Mara joined.");
      await mara.run("join Raid");
      await speech.waitFor("Mara left.");
      // Joins and leaves in another channel are not read.
      await mara.run("join AFK");
      await speech.expectSilence(SPEAK_MS);
    } finally {
      mara.stop();
    }
    expect(speech.texts()).toEqual(["Mara joined.", "Mara left."]);
  });

  it("merges joins that arrive while one waits into one line (AC-22.14, FR-22.34)", async () => {
    speech.clear();
    const crowd = ["Ada", "Ben", "Cleo", "Dan", "Eve", "Finn"].map(
      (name) => new ScriptBot({ name }),
    );
    try {
      await Promise.all(crowd.map((b) => b.connected()));
      await crowd[0]?.run("join Lobby");
      await sleep(500);
      await Promise.all(crowd.slice(1).map((b) => b.run("join Lobby")));
      await speech.waitFor("Several people joined or left.", SPEAK_MS * 4);
      await settle();
      expect(speech.texts()).toEqual(["Ada joined.", "Several people joined or left."]);
    } finally {
      for (const b of crowd) b.stop();
    }
    await settle();
  });

  it("reads being moved only with 'Server and system messages' on (AC-22.14)", async () => {
    speech.clear();
    await bot(["move", USER, "Raid"], { superuser: true, name: "Mover" });
    await bot(["expect", "user", USER, "--in", "Raid"], { name: "EarBot" });
    await speech.expectSilence(SPEAK_MS);
    expect(speech.texts().join(" ")).not.toContain("moved");
    await openReadAloudCard();
    await setReadAloudCheck("Server and system messages", true);
    await browser.keys("Escape");
    await bot(["move", USER, "Lobby"], { superuser: true, name: "Mover" });
    await speech.waitFor("You were moved to Lobby.");
    await settle();
  });

  it("marks the message being read with the pill and the waiting ones (AC-22.19)", async () => {
    speech.clear();
    await alex.run('say "first of three"');
    await alex.run('say "second of three"');
    await alex.run('say "third of three"');
    await waitMessage("third of three");
    await messageRow("first of three").$(".reading-pill").waitForDisplayed({ timeout: 10_000 });
    await expect(messageRow("first of three")).toHaveElementClass("chat-message--reading");
    await expect(messageRow("second of three").$(".reading-waiting")).toHaveText(
      "Waiting to be read",
    );
    await expect(messageRow("third of three").$(".reading-waiting")).toHaveText(
      "Waiting to be read",
    );
  });

  it("skips to the next one and stops all with the pill (AC-22.18)", async () => {
    await pill().$("button=Skip").click();
    await messageRow("second of three").$(".reading-pill").waitForDisplayed({ timeout: 10_000 });
    await expect(messageRow("first of three")).not.toHaveElementClass("chat-message--reading");
    await pill().$("button=Stop all").click();
    await pill().waitForExist({ reverse: true, timeout: 5_000 });
    await expect($(".reading-waiting")).not.toBeExisting();
    await speech.expectSilence(SPEAK_MS);
    const outcomes = speech.utterances().map((u) => [u.outcome, u.text]);
    expect(outcomes).toEqual([
      ["stopped", "Alex: first of three"],
      ["stopped", "Alex: second of three"],
    ]);
    // Read aloud stays on: the next new message is read again (after Alex's flood window).
    await sleep(10_500);
    await alex.run('say "after stop all"');
    await speech.waitFor("Alex: after stop all", SPEAK_MS * 3);
  });

  it("stops all with Ctrl+Shift+S while the window has the focus (AC-22.18)", async () => {
    await settle();
    speech.clear();
    await sleep(10_500);
    await alex.run('say "key one"');
    await alex.run('say "key two"');
    await pill().waitForDisplayed({ timeout: 10_000 });
    await browser.execute(() => {
      (document.activeElement as HTMLElement | null)?.blur();
    });
    await browser.keys(["Control", "Shift", "s"]);
    await pill().waitForExist({ reverse: true, timeout: 5_000 });
    await speech.expectSilence(SPEAK_MS);
    expect(speech.utterances().map((u) => [u.outcome, u.text])).toEqual([
      ["stopped", "Alex: key one"],
    ]);
  });

  it("stops all with an own key while another window has the focus (AC-22.18)", async () => {
    await openSettingsGroup("Microphone");
    await openSettingsAdvanced();
    const field = $(
      "//div[contains(concat(' ', normalize-space(@class), ' '), ' hotkey-row ')][.//span[normalize-space(.)='Stop reading aloud']]//button[contains(@class,'hotkey-row__field')]",
    );
    await field.scrollIntoView();
    await field.click();
    await browser.keys("F8");
    await browser.waitUntil(async () => (await field.getText()).includes("F8"), {
      timeout: 10_000,
      timeoutMsg: "the stop key was not recorded",
    });
    // Turning read aloud on again names the own key, which works everywhere (section 5.3).
    await openReadAloudCard();
    await setReadAloud(false);
    await setReadAloud(true);
    await browser.keys("Escape");
    await noticeToast().waitForDisplayed({ timeout: 10_000 });
    expect(await noticeToast().getProperty("textContent")).toContain("Stop it any time with F8.");
    await closeToasts();

    speech.clear();
    await sleep(10_500);
    const before = (await xdo("search", "--onlyvisible", "--name", ".")).split("\n");
    const viewer: ChildProcess = spawn(
      "gcr-viewer-gtk4",
      [join(repoRoot, "testenv/certs/A/cert.pem")],
      { stdio: "ignore" },
    );
    try {
      let helper = "";
      for (let i = 0; i < 50 && !helper; i++) {
        await sleep(200);
        const now = (await xdo("search", "--onlyvisible", "--name", ".")).split("\n");
        helper = now.find((w) => w && !before.includes(w)) ?? "";
      }
      if (!helper) throw new Error("helper window did not appear");
      await xdo("windowfocus", "--sync", helper);
      await alex.run('say "global one"');
      await alex.run('say "global two"');
      await browser.waitUntil(async () => await pill().isExisting(), {
        timeout: 10_000,
        timeoutMsg: "nothing was being read",
      });
      await xdo("key", "F8");
      await pill().waitForExist({ reverse: true, timeout: 5_000 });
    } finally {
      viewer.kill();
    }
    await speech.expectSilence(SPEAK_MS);
    expect(speech.utterances().map((u) => [u.outcome, u.text])).toEqual([
      ["stopped", "Alex: global one"],
    ]);
  });

  it("does not announce a join to the screen reader that it reads aloud (AC-22.23)", async () => {
    await settle();
    await recordAnnouncements();
    const zoe = new ScriptBot({ name: "Zoe" });
    try {
      await zoe.connected();
      await zoe.run("join Lobby");
      await speech.waitFor("Zoe joined.");
      expect((await announcements()).join(" ")).not.toContain("Zoe joined");
      await openReadAloudCard();
      await setReadAloudCheck("Someone joins or leaves my channel", false);
      await browser.keys("Escape");
      await sleep(2_000);
      await zoe.run("join Raid");
      await browser.waitUntil(
        async () => (await announcements()).join(" ").includes("Zoe left your channel"),
        { timeout: 10_000, timeoutMsg: "the leave was not announced with joins switched off" },
      );
    } finally {
      zoe.stop();
    }
  });
});
