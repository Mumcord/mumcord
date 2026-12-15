// Screenshots of "Help improve Mumcord" (#908), in dark and light, at 1x (1440×900) like the
// mockups and the other settings screenshots:
//   - help-improve-wizard: the setup step (Custom path, so it is "Step 11 of 12")
//   - help-improve-settings: the card under the privacy summary in Privacy & Connections
//   - help-improve-whats-sent: the "What Mumcord sends" dialog
//   - help-improve-prompt: the one-time question after the update
//
// Not part of the suite (outside specs/); it needs no test server:
//   npm run e2e -- --spec e2e/walkthrough/screenshots-help-improve.e2e.ts
import { $, browser } from "@wdio/globals";
import { app } from "../helpers/index.ts";
import { openSettingsGroup } from "../helpers/settings-ui.ts";
import {
  button,
  chooseSetupStyle,
  createIdentity,
  declineTourOffer,
  mainWindowMarker,
  passWelcome,
  voiceToSetupStyle,
  waitForWizardStep,
  wizardPrimary,
} from "../helpers/wizard-util.ts";
import { both, shot, sleep } from "./shots.ts";

/** Picks the light or dark mode on the wizard's "Pick your look" step (a live preview). */
async function pickMode(mode: "dark" | "light"): Promise<void> {
  await waitForWizardStep("appearance");
  await browser.execute((value: string) => {
    document
      .querySelector<HTMLInputElement>(`form.wizard-step input[type='radio'][value='${value}']`)
      ?.click();
  }, mode);
  await sleep(500);
}

/** From "Pick your look" through "Startup and updates" to "Help improve Mumcord". */
async function toHelpImprove(): Promise<void> {
  await wizardPrimary().click();
  await waitForWizardStep("startup");
  await wizardPrimary().click();
  await waitForWizardStep("helpImprove");
  // Nothing focused or hovered, so no focus ring or tooltip is in the picture.
  await browser.execute(() => {
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
  });
  await browser.action("pointer").move({ x: 700, y: 20 }).perform();
  await sleep(1_500);
}

/** Starts the app again with `theme` and the one-time question still open. */
async function restartWithPrompt(theme: "dark" | "light"): Promise<void> {
  const settings = await app.invoke<Record<string, unknown>>("settings_get");
  await app.invoke("settings_update", {
    settings: { ...settings, theme, telemetryAsked: false, updateCheck: "no" },
  });
  await app.restart();
  await browser.setWindowSize(1440, 900);
  await $("//dialog[.//h2[normalize-space(.)='Help improve Mumcord?']]").waitForDisplayed({
    timeout: 30_000,
  });
  await sleep(1_500);
}

describe("screenshots: Help improve Mumcord (#908)", function () {
  this.timeout(600_000);

  before(async () => {
    await app.restart({ freshProfile: true });
    await browser.setWindowSize(1440, 900);
  });

  it("shoots the setup step in dark and light", async () => {
    await passWelcome();
    await createIdentity("Alex");
    await voiceToSetupStyle();
    await chooseSetupStyle("custom");
    await wizardPrimary().click();
    for (const step of ["privateMessages", "notifications", "connections", "features"] as const) {
      await waitForWizardStep(step);
      await wizardPrimary().click();
    }
    await pickMode("dark");
    await toHelpImprove();
    await shot("help-improve-wizard-dark");
    await button("Back").click();
    await waitForWizardStep("startup");
    await button("Back").click();
    await pickMode("light");
    await toHelpImprove();
    await shot("help-improve-wizard-light");
    await button("Continue without").click();
    await waitForWizardStep("summary");
    await button("Start Mumcord").click();
    await mainWindowMarker().waitForExist({ timeout: 30_000 });
    await declineTourOffer();
  });

  it("shoots the settings card in dark and light", async () => {
    await both("help-improve-settings", async () => {
      await openSettingsGroup("Privacy & Connections");
    });
  });

  it("shoots what is sent in dark and light", async () => {
    await both("help-improve-whats-sent", async () => {
      await openSettingsGroup("Privacy & Connections");
      await button("Show what's sent").click();
      await $("(//dialog[.//h2[normalize-space(.)='What Mumcord sends']]//dt)[1]").waitForExist({
        timeout: 15_000,
      });
    });
  });

  it("shoots the one-time question in dark and light", async () => {
    for (const mode of ["dark", "light"] as const) {
      await restartWithPrompt(mode);
      await shot(`help-improve-prompt-${mode}`);
    }
  });
});
