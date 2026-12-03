// Read aloud (spec 22) in the E2E tests: the app speaks through the fake speech backend, which
// writes one line per utterance to a file instead of speaking (section 8.6, debug builds only).
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { $, browser } from "@wdio/globals";
import { artifactsDir } from "./paths.ts";
import { openSettingsGroup, settingsCard } from "./settings-ui.ts";

/** One recorded utterance of the fake backend. */
export interface Utterance {
  outcome: "finished" | "stopped" | "failed";
  voice: string;
  speed: number;
  volume: number;
  text: string;
}

/** The fake speech backend's files for one spec file. */
export class FakeSpeech {
  readonly record: string;
  readonly state: string;

  constructor(name: string) {
    const dir = join(artifactsDir, "read-aloud", name);
    mkdirSync(dir, { recursive: true });
    this.record = join(dir, "speech.log");
    this.state = join(dir, "state");
    this.clear();
    this.available();
  }

  /** The app environment: each utterance "speaks" for `speakMs`. */
  env(speakMs = 50): Record<string, string> {
    return {
      MUMCORD_TEST_SPEECH: this.record,
      MUMCORD_TEST_SPEECH_MS: String(speakMs),
      MUMCORD_TEST_SPEECH_STATE: this.state,
    };
  }

  clear(): void {
    writeFileSync(this.record, "");
  }

  /** Makes the next availability check report `state`. */
  report(state: "not_installed" | "no_voice"): void {
    writeFileSync(this.state, state);
  }

  available(): void {
    rmSync(this.state, { force: true });
  }

  utterances(): Utterance[] {
    if (!existsSync(this.record)) return [];
    return readFileSync(this.record, "utf8")
      .split("\n")
      .filter((line) => line !== "")
      .map((line) => {
        const [outcome, voice, speed, volume, ...text] = line.split("\t");
        return {
          outcome: outcome as Utterance["outcome"],
          voice,
          speed: Number(speed),
          volume: Number(volume),
          text: text.join("\t"),
        };
      });
  }

  texts(): string[] {
    return this.utterances().map((u) => u.text);
  }

  /** Waits until an utterance containing `text` was recorded (it ended, as the fake writes then). */
  async waitFor(text: string, timeout = 20_000): Promise<Utterance> {
    let found: Utterance | undefined;
    await browser.waitUntil(
      () => {
        found = this.utterances().find((u) => u.text.includes(text));
        return found !== undefined;
      },
      {
        timeout,
        timeoutMsg: `"${text}" was not spoken; spoken: ${JSON.stringify(this.texts())}`,
      },
    );
    return found as Utterance;
  }

  /** Checks that nothing new is spoken for `ms`. */
  async expectSilence(ms = 3_000): Promise<void> {
    const before = this.texts().length;
    await new Promise((resolve) => setTimeout(resolve, ms));
    const after = this.texts();
    if (after.length !== before) {
      throw new Error(`spoken unexpectedly: ${JSON.stringify(after.slice(before))}`);
    }
  }
}

/** The "Read aloud" card in Settings → Chat & Notifications, opened. */
export async function openReadAloudCard(): Promise<ReturnType<typeof settingsCard>> {
  await openSettingsGroup("Chat & Notifications");
  const card = settingsCard("Read aloud");
  await card.scrollIntoView();
  await card.waitForDisplayed({ timeout: 10_000 });
  return card;
}

/** The main switch of the card. */
export function readAloudSwitch() {
  return settingsCard("Read aloud").$(
    ".//div[contains(concat(' ',normalize-space(@class),' '),' settings-switch ')][.//*[normalize-space(.)='Read aloud']]//input[@role='switch']",
  );
}

/** A checkbox of the card by its label. */
export function readAloudCheck(label: string) {
  return settingsCard("Read aloud").$(
    `.//input[@type='checkbox'][@id=//label[normalize-space(.)="${label}"]/@for]`,
  );
}

/** Sets a checkbox of the open card. */
export async function setReadAloudCheck(label: string, on: boolean): Promise<void> {
  const box = readAloudCheck(label);
  await box.waitForExist({ timeout: 10_000 });
  if ((await box.isSelected()) !== on) await box.click();
  await browser.waitUntil(async () => (await box.isSelected()) === on, {
    timeout: 5_000,
    timeoutMsg: `"${label}" did not become ${String(on)}`,
  });
}

/** Turns the main switch of the open card on or off. */
export async function setReadAloud(on: boolean): Promise<void> {
  const toggle = readAloudSwitch();
  await toggle.waitForEnabled({ timeout: 15_000 });
  if ((await toggle.isSelected()) !== on) await toggle.click();
  await browser.waitUntil(async () => (await toggle.isSelected()) === on, {
    timeout: 5_000,
    timeoutMsg: `read aloud did not turn ${on ? "on" : "off"}`,
  });
}

/** Turns read aloud on (with `checks` set) and closes the settings again. */
export async function readAloudOn(checks: Record<string, boolean> = {}): Promise<void> {
  await openReadAloudCard();
  await setReadAloud(true);
  for (const [label, on] of Object.entries(checks)) await setReadAloudCheck(label, on);
  await browser.keys("Escape");
  await $(".settings__nav").waitForExist({ reverse: true, timeout: 10_000 });
}
