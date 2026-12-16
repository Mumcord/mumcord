import { spawn, type ChildProcess } from "node:child_process";
import { join } from "node:path";
import { browser, expect, $ } from "@wdio/globals";
import { app, repoRoot, testenv } from "../../helpers/index.ts";
import { run } from "../../helpers/run.ts";
import {
  addFirstServer,
  finishWizard,
  joinChannel,
  ScriptBot,
  selectChannel,
  USER,
  waitMessage,
} from "../../helpers/chat-ui.ts";

/** The stand-in notification service: its "notify <id>" lines and a way to click. */
class FakeNotifications {
  private out = "";
  constructor(private readonly child: ChildProcess) {
    child.stdout?.on("data", (d: Buffer) => (this.out += d.toString()));
  }

  /** Id of the next notification shown (or replaced) after `since` output characters. */
  async nextNotify(since: number): Promise<number> {
    let id = 0;
    await browser.waitUntil(
      () => {
        const match = /notify (\d+)/.exec(this.out.slice(since));
        if (match) id = Number(match[1]);
        return match !== null;
      },
      { timeout: 15_000, timeoutMsg: "no system notification was shown" },
    );
    return id;
  }

  mark(): number {
    return this.out.length;
  }

  click(id: number): void {
    this.child.stdin?.write(`click ${String(id)}\n`);
  }

  stop(): void {
    this.child.kill();
  }
}

async function startNotificationService(): Promise<FakeNotifications> {
  const script = join(repoRoot, "e2e", "specs", "chat", "fake-notifications.py");
  const child = spawn("python3", ["-I", script], { stdio: ["pipe", "pipe", "inherit"] });
  for (let i = 0; i < 50; i++) {
    const r = await run("gdbus", [
      "call", "--session", "--dest", "org.freedesktop.DBus", "--object-path", "/org/freedesktop/DBus",
      "--method", "org.freedesktop.DBus.NameHasOwner", "org.freedesktop.Notifications",
    ]);
    if (r.stdout.includes("true")) return new FakeNotifications(child);
    await new Promise((res) => setTimeout(res, 100));
  }
  child.kill();
  throw new Error("fake notification service did not take the bus name");
}

function chatTitle(name: string) {
  return $(`//h2[contains(@class,'chat-header__title') and contains(normalize-space(.),'${name}')]`);
}

/** Text of the focused element: the message list focuses the message it jumped to. */
async function focusedText(): Promise<string> {
  return browser.execute(() => document.activeElement?.textContent ?? "");
}

// Issue #1006: clicking a system notification opens the message it announced in the right
// place: the channel chat it was written in or the private chat with the sender, scrolled to and
// focusing the message. Driven through the real D-Bus path (Notify, ActionInvoked) against a
// stand-in notification service.
describe("chat: clicking a system notification (issue #1006)", () => {
  let service: FakeNotifications;
  let raidBot: ScriptBot;

  before(async () => {
    await testenv.up("v15");
    service = await startNotificationService();
    await app.restart({});
    await finishWizard();
    await addFirstServer(testenv.ports.v15);
    await joinChannel("Lobby");
    const settings = await app.invoke<Record<string, unknown>>("settings_get");
    // New messages notify with the system notification while Mumcord is in the background (#1115).
    const events = settings.events as Record<string, unknown>;
    await app.invoke("settings_update", {
      settings: { ...settings, events: { ...events, message: { with: "both", system: true } } },
    });
    raidBot = new ScriptBot({ name: "RaidBot" });
    await raidBot.connected();
    await raidBot.run("join Raid");
    await selectChannel("Raid");
    const follow = $("//button[contains(@class,'follow-toggle') and @aria-pressed]");
    await follow.click();
    await expect(follow).toHaveAttribute("aria-pressed", "true");
  });

  after(() => {
    raidBot.stop();
    service.stop();
  });

  it("opens the channel chat at the message", async () => {
    await selectChannel("Lobby");
    await browser.minimizeWindow();
    const since = service.mark();
    await raidBot.run('say --channel Raid "pull at eight"');
    const id = await service.nextNotify(since);
    service.click(id);
    await chatTitle("Raid").waitForDisplayed({ timeout: 10_000 });
    await waitMessage("pull at eight");
    await browser.waitUntil(async () => (await focusedText()).includes("pull at eight"), {
      timeoutMsg: "the clicked message was not focused",
    });
  });

  it("opens the private chat with the sender at the message", async () => {
    await selectChannel("Lobby");
    await browser.minimizeWindow();
    const since = service.mark();
    await raidBot.run(`pm ${USER} "psst over here"`);
    const id = await service.nextNotify(since);
    service.click(id);
    await chatTitle("RaidBot").waitForDisplayed({ timeout: 10_000 });
    await waitMessage("psst over here");
    await browser.waitUntil(async () => (await focusedText()).includes("psst over here"), {
      timeoutMsg: "the clicked private message was not focused",
    });
  });
});
