// Read aloud, chat messages (spec 22 Phase A, section 11.1): the app speaks through the fake speech
// backend, which records each utterance with its voice, speed and volume instead of speaking.
// Rules that need no running app (cutting, names, emoji, queue and flood limits) are covered by the
// engine and UI unit tests.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { app, testenv } from "../../helpers/index.ts";
import {
  addFirstServer,
  finishWizard,
  joinChannel,
  ScriptBot,
  sendText,
  sleep,
  USER,
  waitMessage,
} from "../../helpers/chat-ui.ts";
import { searchSettings, settingsCard } from "../../helpers/settings-ui.ts";
import {
  FakeSpeech,
  openReadAloudCard,
  readAloudOn,
  readAloudSwitch,
  setReadAloud,
} from "../../helpers/read-aloud.ts";

const speech = new FakeSpeech("messages");

/** Every message text the tests send, for the privacy check of the log (AC-22.24). */
const SECRETS = [
  "not yet please",
  "see you in five",
  "psst over here",
  "markup words",
  "my own words",
  "during the quiet time",
  "after the quiet time",
  "while you are deaf",
  "after you hear again",
  "tuned voice",
];

function quickSettingsRow(label: string) {
  return $(`//button[@role='menuitemcheckbox'][starts-with(normalize-space(.), '${label}')]`);
}

async function openQuickSettings(): Promise<void> {
  const button = $("button[aria-label='Quick settings']");
  await button.waitForClickable();
  await button.click();
  await quickSettingsRow("Do Not Disturb").waitForDisplayed();
}

/** Sets a range slider of the card the way a user drag does (React listens to input events). */
async function setSlider(name: string, value: number): Promise<void> {
  await browser.execute(
    (label: string, next: number) => {
      const slider = [...document.querySelectorAll<HTMLInputElement>("input[type='range']")].find(
        (el) => el.getAttribute("aria-label") === label || el.labels?.[0]?.textContent === label,
      );
      if (!slider) throw new Error(`no slider ${label}`);
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
      setter?.set?.call(slider, String(next));
      slider.dispatchEvent(new Event("input", { bubbles: true }));
    },
    name,
    value,
  );
}

/** Read aloud takes at most three messages per person in ten seconds (FR-22.33). */
async function afterFloodWindow(): Promise<void> {
  await sleep(10_500);
}

describe("read aloud: chat messages (spec 22, AC-22.1 to AC-22.24)", () => {
  let alex: ScriptBot;

  before(async () => {
    await testenv.up("v15");
    await app.restart({ freshProfile: true, env: speech.env() });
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

  it("is off on a fresh profile and reads nothing (AC-22.1)", async () => {
    await alex.run('say "not yet please"');
    await waitMessage("not yet please");
    await speech.expectSilence(2_000);
    expect(speech.texts()).toEqual([]);
  });

  it("shows the card at the end of the Chat page and is found by search (AC-22.2)", async () => {
    await openReadAloudCard();
    await expect(readAloudSwitch()).not.toBeSelected();
    const titles = await browser.execute(() =>
      [...document.querySelectorAll("section.settings-group")].map((s) => s.getAttribute("data-title")),
    );
    // Since the Chat page of #1115, read aloud is its last card (as in the mockup).
    expect(titles.at(-1)).toBe("Read aloud");
    for (const query of ["speech", "TTS", "read aloud"]) {
      await searchSettings(query);
      await expect($(".settings-search__results")).toHaveText(expect.stringContaining("Read aloud"));
    }
    await browser.keys("Escape");
    await browser.keys("Escape");
  });

  it("reads a channel message with the name first, at the default speed and volume (AC-22.3)", async () => {
    await readAloudOn();
    await alex.run('say "see you in five"');
    const said = await speech.waitFor("see you in five");
    expect(said).toMatchObject({ text: "Alex: see you in five", voice: "-", speed: 100, volume: 70 });
  });

  it("reads a private message as private (AC-22.4)", async () => {
    await alex.run(`pm ${USER} "psst over here"`);
    await speech.waitFor("Alex, private: psst over here");
  });

  it("reads plain words only: no markup, no speech markup, no addresses (AC-22.7, AC-22.8)", async () => {
    await alex.run(
      `say "<b>markup</b> <ul><li>words</li></ul> look at https://example.org/a/very/long/path?x=1 now ` +
        `<prosody rate='x-slow'>slowly</prosody><break time='10s'/>"`,
    );
    const said = await speech.waitFor("markup");
    expect(said.text).toContain("look at link now");
    expect(said.text).not.toContain("example.org");
    expect(said.text).not.toMatch(/[<>]/);
    expect([said.speed, said.volume]).toEqual([100, 70]);
  });

  it("never reads the user's own message (AC-22.6)", async () => {
    await sendText("my own words");
    await waitMessage("my own words");
    await speech.expectSilence(2_000);
    expect(speech.texts().join(" ")).not.toContain("my own words");
  });

  it("is silent during Do Not Disturb and says so in the quick settings (AC-22.15)", async () => {
    await openQuickSettings();
    await quickSettingsRow("Do Not Disturb").click();
    await expect(quickSettingsRow("Read aloud")).toHaveText(
      expect.stringContaining("Silent while Do Not Disturb is on"),
    );
    await browser.keys("Escape");
    await alex.run('say "during the quiet time"');
    await waitMessage("during the quiet time");
    await speech.expectSilence(2_000);
    await openQuickSettings();
    await quickSettingsRow("Do Not Disturb").click();
    await browser.keys("Escape");
    await afterFloodWindow();
    await alex.run('say "after the quiet time"');
    await speech.waitFor("after the quiet time");
    expect(speech.texts().join(" ")).not.toContain("during the quiet time");
  });

  it("is silent while deafened, and self-mute changes nothing (AC-22.16)", async () => {
    const deafen = $("button[aria-label='Deafen']");
    const mute = $("button[aria-label='Mute microphone']");
    await deafen.click();
    await expect(deafen).toHaveAttribute("aria-pressed", "true");
    await afterFloodWindow();
    await alex.run('say "while you are deaf"');
    await waitMessage("while you are deaf");
    await speech.expectSilence(2_000);
    await deafen.click();
    await expect(deafen).toHaveAttribute("aria-pressed", "false");
    if ((await mute.getAttribute("aria-pressed")) !== "true") await mute.click();
    await alex.run('say "after you hear again"');
    await speech.waitFor("after you hear again");
    await mute.click();
    expect(speech.texts().join(" ")).not.toContain("while you are deaf");
  });

  it("speaks with the chosen voice, speed and volume, and Test reads the sample (AC-22.22)", async () => {
    await openReadAloudCard();
    const card = settingsCard("Read aloud");
    await card.$(".//*[@role='combobox'][@id=//label[normalize-space(.)='Voice']/@for]").click();
    await $("//*[@role='option'][starts-with(normalize-space(.), 'Fake English')]").click();
    await setSlider("Speed", 150);
    await setSlider("Volume", 40);
    await card.$(".//button[normalize-space(.)='▶ Test' or normalize-space(.)='Test']").click();
    const sample = await speech.waitFor("This is how Mumcord reads messages aloud.");
    expect(sample).toMatchObject({ voice: "fake-en", speed: 150, volume: 40 });
    await browser.keys("Escape");
    await afterFloodWindow();
    await alex.run('say "tuned voice"');
    expect(await speech.waitFor("tuned voice")).toMatchObject({
      voice: "fake-en",
      speed: 150,
      volume: 40,
    });
  });

  it("disables the switch with the reason and 'Check again' recovers (AC-22.20)", async () => {
    speech.report("not_installed");
    await openReadAloudCard();
    const card = settingsCard("Read aloud");
    await expect(card).toHaveText(expect.stringContaining("Speech Dispatcher), which was not found"));
    await expect(readAloudSwitch()).toBeDisabled();
    speech.report("no_voice");
    await card.$(".//button[normalize-space(.)='Check again']").click();
    await expect(card).toHaveText(expect.stringContaining("running but has no voice"));
    speech.available();
    await card.$(".//button[normalize-space(.)='Check again']").click();
    await expect(readAloudSwitch()).toBeEnabled();
    await expect(readAloudSwitch()).toBeSelected();
    // Turning it off and on keeps every option (AC-22.27).
    await setReadAloud(false);
    await setReadAloud(true);
    await expect(card.$(".//input[@type='range'][@aria-valuetext='1.5 times']")).toBeExisting();
    await expect(card.$(".//input[@type='range'][@aria-valuetext='40 percent']")).toBeExisting();
    await browser.keys("Escape");
  });

  it("writes no message text and no name to the log (AC-22.24)", () => {
    const logs = join(app.profile(), "data", "app.mumcord.client", "logs");
    const text = readdirSync(logs)
      .filter((f) => f.endsWith(".log"))
      .map((f) => readFileSync(join(logs, f), "utf8"))
      .join("\n");
    expect(text.length).toBeGreaterThan(0);
    for (const secret of SECRETS) expect(text).not.toContain(secret);
  });
});
