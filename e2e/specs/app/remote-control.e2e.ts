// Spec 23 phase A (#865): `mumcord rpc` sent by the built binary to the running app.
// AC-23.1 (off by default, no socket), AC-23.3/23.4 (mute, microphone permission), AC-23.5
// (unmute notice), AC-23.6/23.7 (remote push-to-talk marker and safety limit), AC-23.8,
// AC-23.10, AC-23.13 (window), AC-23.14 (usage, help, version), AC-23.15 (switch off removes
// the socket), AC-23.16 (owner-only permissions) and AC-23.2 (nothing running).
// Phase B: the D-Bus name follows the main switch (AC-23.22), D-Bus methods behave like the
// command line (AC-23.23) and `open` / `OpenUrl` hand links to the link handling (AC-23.24).
// D-Bus calls go to the container's private session bus, which instance A uses.
import { existsSync, statSync } from "node:fs";
import { join } from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { app, bin, testenv } from "../../helpers/index.ts";
import { run } from "../../helpers/run.ts";
import { addAndConnect, completeWizard, joinIfReadOnly } from "../../helpers/voice-ui.ts";
import { windowVisible } from "./flows.ts";

const ME = "RemoteQA";
const LIMIT_MS = 1500;

const runtimeDir = process.env.XDG_RUNTIME_DIR;
const socketDir = runtimeDir ? join(runtimeDir, "mumcord") : undefined;
const socket = socketDir ? join(socketDir, "rpc.sock") : undefined;

const DBUS_NAME = "app.mumcord.client.RemoteControl";
const DBUS_PATH = "/app/mumcord/client/RemoteControl";
const DBUS_INTERFACE = "app.mumcord.client.RemoteControl1";

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const gdbus = (...args: string[]) => run("gdbus", ["call", "--session", ...args]);
/** Calls a method of the remote control interface; a refusal exits non-zero with its name. */
const dbusCall = (method: string, ...args: string[]) =>
  gdbus("--dest", DBUS_NAME, "--object-path", DBUS_PATH, "--method", `${DBUS_INTERFACE}.${method}`, ...args);

async function dbusOwned(): Promise<boolean> {
  const result = await gdbus(
    "--dest", "org.freedesktop.DBus", "--object-path", "/org/freedesktop/DBus",
    "--method", "org.freedesktop.DBus.NameHasOwner", DBUS_NAME,
  );
  return result.stdout.includes("true");
}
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
    expect(await dbusOwned()).toBe(false);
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

  it("offers the D-Bus interface while remote control is on (AC-23.22)", async () => {
    await browser.waitUntil(dbusOwned, { timeout: 5_000, timeoutMsg: "D-Bus name not owned" });
    const xml = await gdbus(
      "--dest", DBUS_NAME, "--object-path", DBUS_PATH,
      "--method", "org.freedesktop.DBus.Introspectable.Introspect",
    );
    for (const method of ["Mute", "ToggleMute", "Deafen", "StartTalking", "StopTalking", "ShowWindow", "OpenUrl"]) {
      expect(xml.stdout).toMatch(new RegExp(`<method name=\\\\?"${method}\\\\?"`));
    }
  });

  it("mutes, refuses and holds push-to-talk over D-Bus like the command line (AC-23.23)", async () => {
    expect((await dbusCall("Mute")).code).toBe(0);
    await expectMuted(true);
    await updateSettings({ remoteControlMicrophone: false });
    const refused = await dbusCall("Unmute");
    expect(refused.code).not.toBe(0);
    expect(refused.stderr).toContain(`${DBUS_INTERFACE}.Error.NotAllowed`);
    await expectMuted(true);
    await updateSettings({ remoteControlMicrophone: true });
    expect((await dbusCall("ToggleMute")).code).toBe(0);
    await expectMuted(false);
    expect((await dbusCall("StartTalking")).code).toBe(0);
    await marker().waitForExist({ timeout: 5_000 });
    expect((await dbusCall("StopTalking")).code).toBe(0);
    await marker().waitForExist({ timeout: 5_000, reverse: true });
    expect((await dbusCall("HideWindow")).code).toBe(0);
    expect((await dbusCall("ShowWindow")).code).toBe(0);
  });

  it("opens only mumble:// links, by command line and D-Bus (AC-23.24)", async () => {
    const link = `mumble://${ME}@${testenv.address("v15")}/`;
    const wrong = await rpc("open", "https://example.org");
    expect(wrong.code).toBe(2);
    expect(wrong.stderr).toContain("only mumble:// and mumcord:// links can be opened");
    const refused = await dbusCall("OpenUrl", "https://example.org");
    expect(refused.stderr).toContain("org.freedesktop.DBus.Error.InvalidArgs");

    // The saved test server is connected already: the link only brings the window up.
    expect((await rpc("hide")).code).toBe(0);
    expect((await rpc("open", link)).code).toBe(0);
    await browser.waitUntil(windowVisible, { timeout: 5_000, timeoutMsg: "open did not show the window" });
    expect((await dbusCall("HideWindow")).code).toBe(0);
    expect((await dbusCall("OpenUrl", link)).code).toBe(0);
    await browser.waitUntil(windowVisible, { timeout: 5_000, timeoutMsg: "OpenUrl did not show the window" });
  });

  it("closes the socket when the main switch goes off (AC-23.15)", async () => {
    await updateSettings({ remoteControl: false });
    if (socket) {
      await browser.waitUntil(() => !existsSync(socket), { timeout: 5_000, timeoutMsg: "socket left" });
    }
    await browser.waitUntil(async () => !(await dbusOwned()), { timeout: 5_000, timeoutMsg: "name kept" });
    expect((await rpc("mute")).code).toBe(3);
    await expectMuted(false);
  });
});
