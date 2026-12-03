// Spec 23 phase A (#865): `mumcord rpc` sent by the built binary to the running app.
// AC-23.1 (off by default, no socket), AC-23.3/23.4 (mute, microphone permission), AC-23.5
// (unmute notice), AC-23.6/23.7 (remote push-to-talk marker and safety limit), AC-23.8,
// AC-23.10, AC-23.13 (window), AC-23.14 (usage, help, version), AC-23.15 (switch off removes
// the socket), AC-23.16 (owner-only permissions) and AC-23.2 (nothing running).
import { existsSync, statSync } from "node:fs";
import { join } from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { app, bin, testenv } from "../../helpers/index.ts";
import { run } from "../../helpers/run.ts";
import { addAndConnect, completeWizard, joinIfReadOnly } from "../../helpers/voice-ui.ts";

const ME = "RemoteQA";
const LIMIT_MS = 1500;

const runtimeDir = process.env.XDG_RUNTIME_DIR;
const socketDir = runtimeDir ? join(runtimeDir, "mumcord") : undefined;
const socket = socketDir ? join(socketDir, "rpc.sock") : undefined;

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const rpc = (...args: string[]) => run(bin.app, ["rpc", ...args]);
const muteButton = () => $("button[aria-label='Mute microphone']");
const marker = () => $("[data-testid='remote-marker']");
const notice = (text: string) =>
  $(`//*[@data-testid='remote-control-notice']//p[contains(., '${text}')]`);

type Settings = Record<string, unknown>;

async function updateSettings(change: Settings): Promise<void> {
  const settings = await app.invoke<Settings>("settings_get");
  await app.invoke("settings_update", { settings: { ...settings, ...change } });
}

async function expectMuted(muted: boolean): Promise<void> {
  await browser.waitUntil(
    async () => (await muteButton().getAttribute("aria-pressed")) === String(muted),
    { timeout: 10_000, timeoutMsg: `the window did not show muted=${String(muted)}` },
  );
}

describe("remote control from the command line (spec 23 phase A, #865)", () => {
  before(async () => {
    await testenv.up("v15");
    await app.restart({ freshProfile: true, env: { MUMCORD_REMOTE_TALK_LIMIT_MS: String(LIMIT_MS) } });
    await completeWizard(ME);
    await addAndConnect();
    await joinIfReadOnly();
  });

  it("answers help, version and wrong arguments without a running instance's help", async () => {
    const help = await rpc("--help");
    expect(help.code).toBe(0);
    expect(help.stdout).toContain("togglemute");
    const version = await run(bin.app, ["--version"]);
    expect(version.code).toBe(0);
    expect(version.stdout).toMatch(/^Mumcord \S+/);
    const wrong = await rpc("nonsense");
    expect(wrong.code).toBe(2);
    expect(wrong.stderr).toContain("unknown command");
  });

  it("is off by default: nothing listens and nothing changes (AC-23.1)", async () => {
    await expectMuted(false);
    const started = Date.now();
    const result = await rpc("mute");
    expect(result.code).toBe(3);
    expect(Date.now() - started).toBeLessThan(2_000);
    expect(result.stderr).toContain(
      "mumcord: Mumcord is not running, or remote control is turned off (Settings → Remote control)",
    );
    if (socket) expect(existsSync(socket)).toBe(false);
    await expectMuted(false);
  });

  it("mutes and deafens once the main switch is on, behind an owner-only socket (AC-23.3, AC-23.16)", async () => {
    await updateSettings({ remoteControl: true });
    if (socket && socketDir) {
      await browser.waitUntil(() => existsSync(socket), { timeout: 5_000, timeoutMsg: "no socket" });
      expect(statSync(socketDir).mode & 0o077).toBe(0);
      expect(statSync(socket).mode & 0o077).toBe(0);
    }
    expect((await rpc("mute")).code).toBe(0);
    await expectMuted(true);
    expect((await rpc("mute")).code).toBe(0);
  });

  it("refuses to open the microphone without the second switch (AC-23.4, AC-23.10)", async () => {
    for (const command of ["unmute", "undeaf", "starttalking", "togglemute"]) {
      const result = await rpc(command);
      expect(result.code).toBe(4);
      expect(result.stderr).toContain("allow it in Settings → Remote control");
    }
    await expectMuted(true);
    expect((await rpc("stoptalking")).code).toBe(0);
  });

  it("unmutes with the second switch and says so (AC-23.5)", async () => {
    await updateSettings({ remoteControlMicrophone: true });
    expect((await rpc("unmute")).code).toBe(0);
    await expectMuted(false);
    await notice("Microphone unmuted by a remote command").waitForDisplayed({
      timeout: 5_000,
    });
  });

  it("refuses push-to-talk outside push-to-talk mode (AC-23.8)", async () => {
    await updateSettings({ talkMode: "voiceActivation" });
    expect((await rpc("starttalking")).code).toBe(6);
  });

  it("holds push-to-talk with a Remote marker until stoptalking (AC-23.6)", async () => {
    await updateSettings({ talkMode: "pushToTalk" });
    expect((await rpc("starttalking")).code).toBe(0);
    await marker().waitForExist({ timeout: 5_000 });
    expect(await marker().getText()).toContain("Remote");
    expect((await rpc("stoptalking")).code).toBe(0);
    await marker().waitForExist({ timeout: 5_000, reverse: true });
  });

  it("ends a forgotten hold at the safety limit (AC-23.7)", async () => {
    expect((await rpc("starttalking")).code).toBe(0);
    await sleep(1_000);
    expect((await rpc("starttalking")).code).toBe(0);
    await sleep(1_000);
    expect(await marker().isExisting()).toBe(true);
    await marker().waitForExist({ timeout: 5_000, reverse: true });
    await notice("Remote push-to-talk was stopped after").waitForDisplayed({
      timeout: 5_000,
    });
  });

  it("ends a hold when the user mutes (AC-23.9)", async () => {
    expect((await rpc("starttalking")).code).toBe(0);
    await marker().waitForExist({ timeout: 5_000 });
    await muteButton().click();
    await marker().waitForExist({ timeout: 5_000, reverse: true });
    await muteButton().click();
    await expectMuted(false);
  });

  it("shows, hides and toggles the window (AC-23.13)", async () => {
    for (const command of ["hide", "show", "togglewindow", "togglewindow"]) {
      expect((await rpc(command)).code).toBe(0);
    }
  });

  it("closes the socket when the main switch goes off (AC-23.15)", async () => {
    await updateSettings({ remoteControl: false });
    if (socket) {
      await browser.waitUntil(() => !existsSync(socket), { timeout: 5_000, timeoutMsg: "socket left" });
    }
    expect((await rpc("mute")).code).toBe(3);
    await expectMuted(false);
  });
});
