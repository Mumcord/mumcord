import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type Settings } from "../../../api";
import { chooseOption, optionLabels } from "../../../components/SelectTestUtils";
import { applyLanguage } from "../../../i18n";
import { getToasts, resetNotifications } from "../../notifications/notificationStore";
import { resetReadAloudStore } from "../../readAloud/readAloudStore";
import { ReadAloudCard } from "./ReadAloudCard";

let api: MockApi;
let settings: Settings;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
  settings = await api.settingsGet();
});

afterEach(() => {
  vi.restoreAllMocks();
  resetReadAloudStore();
  resetNotifications();
  setApi(undefined);
});

/**
 * "Check again" once the running check has finished. The new status can show a render before
 * the button is enabled again, and a click on the disabled button does nothing.
 */
async function checkAgainButton() {
  const button = screen.getByRole("button", { name: "Check again" });
  await waitFor(() => {
    expect(button).toBeEnabled();
  });
  return button;
}

describe("ReadAloudCard", () => {
  it("is off by default with the defaults of the mockup", async () => {
    render(<ReadAloudCard settings={settings} update={vi.fn()} />);
    const voice = screen.getByRole("combobox", { name: "Voice" });
    await waitFor(() => {
      expect(optionLabels(voice)).toContain("Anna (German (Germany))");
    });
    expect(screen.getByRole("switch", { name: "Read aloud" })).not.toBeChecked();
    const what = screen.getByRole("group", { name: "What to read" });
    expect(within(what).getByRole("checkbox", { name: "Chat in my channel" })).toBeChecked();
    expect(within(what).getByRole("checkbox", { name: "Private messages" })).toBeChecked();
    expect(
      within(what).getByRole("checkbox", { name: "Only messages that mention me" }),
    ).not.toBeChecked();
    expect(voice).toHaveTextContent("System default");
    expect(screen.getByRole("slider", { name: "Speed" })).toHaveAttribute(
      "aria-valuetext",
      "1.0 times",
    );
    expect(screen.getByRole("slider", { name: "Volume" })).toHaveAttribute(
      "aria-valuetext",
      "70 percent",
    );
    expect(screen.getByRole("checkbox", { name: "Read the sender's name first" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Shorten long messages" })).toBeChecked();
    expect(screen.getByText(/Plays on your system's default output device/)).toBeVisible();
  });

  it("turns read aloud on and keeps the other options", () => {
    const update = vi.fn();
    render(<ReadAloudCard settings={settings} update={update} />);
    fireEvent.click(screen.getByRole("switch", { name: "Read aloud" }));
    expect(update).toHaveBeenCalledWith({ readAloud: { ...settings.readAloud, enabled: true } });
  });

  it("has the three event switches with their defaults (FR-22.2)", () => {
    const update = vi.fn();
    render(<ReadAloudCard settings={settings} update={update} />);
    const what = screen.getByRole("group", { name: "What to read" });
    const joins = within(what).getByRole("checkbox", {
      name: "Someone joins or leaves my channel",
    });
    const shares = within(what).getByRole("checkbox", {
      name: "Someone starts a screen share or watch party",
    });
    const system = within(what).getByRole("checkbox", { name: "Server and system messages" });
    expect(joins).toBeChecked();
    expect(shares).not.toBeChecked();
    expect(system).not.toBeChecked();
    fireEvent.click(joins);
    expect(update).toHaveBeenLastCalledWith({ readAloud: { ...settings.readAloud, joins: false } });
    fireEvent.click(shares);
    expect(update).toHaveBeenLastCalledWith({ readAloud: { ...settings.readAloud, shares: true } });
    fireEvent.click(system);
    expect(update).toHaveBeenLastCalledWith({
      readAloud: { ...settings.readAloud, systemMessages: true },
    });
  });

  it("says once how to stop it when turned on, with the default key (section 5.3)", () => {
    render(<ReadAloudCard settings={settings} update={vi.fn()} />);
    fireEvent.click(screen.getByRole("switch", { name: "Read aloud" }));
    expect(getToasts().map((toast) => toast.text)).toEqual([
      "Read aloud is on. Stop it any time with Ctrl+Shift+S while Mumcord is in front. " +
        "Set a key that works everywhere in Settings → Hotkeys.",
    ]);
  });

  it("says when a screen reader runs, and not otherwise (FR-22.45)", async () => {
    const hint =
      "A screen reader is running. Mumcord reads each message only once, with the voice chosen here.";
    const check = vi.spyOn(api, "readAloudCheck");
    render(<ReadAloudCard settings={settings} update={vi.fn()} />);
    await waitFor(() => {
      expect(check).toHaveBeenCalled();
    });
    expect(screen.queryByText(hint)).toBeNull();
    check.mockResolvedValue({
      status: { availability: "available", silenced: null, speaking: null, waiting: [] },
      voices: [],
      screenReader: true,
    });
    cleanup();
    render(<ReadAloudCard settings={settings} update={vi.fn()} />);
    expect(await screen.findByText(hint)).toBeVisible();
  });

  it("disables the two chat options while only mentions are read, keeping their values", () => {
    const readAloud = { ...settings.readAloud, mentionsOnly: true, privateMessages: false };
    render(<ReadAloudCard settings={{ ...settings, readAloud }} update={vi.fn()} />);
    const channel = screen.getByRole("checkbox", { name: "Chat in my channel" });
    const pm = screen.getByRole("checkbox", { name: "Private messages" });
    expect(channel).toBeDisabled();
    expect(channel).toBeChecked();
    expect(pm).toBeDisabled();
    expect(pm).not.toBeChecked();
  });

  it("saves voice, speed and volume", async () => {
    const update = vi.fn();
    render(<ReadAloudCard settings={settings} update={update} />);
    const voice = screen.getByRole("combobox", { name: "Voice" });
    await waitFor(() => {
      expect(optionLabels(voice)).toContain("Samantha (American English)");
    });
    chooseOption(voice, "Samantha (American English)");
    expect(update).toHaveBeenLastCalledWith({
      readAloud: { ...settings.readAloud, voice: "mock-en-us" },
    });
    fireEvent.change(screen.getByRole("slider", { name: "Speed" }), { target: { value: "150" } });
    expect(update).toHaveBeenLastCalledWith({
      readAloud: { ...settings.readAloud, speedPercent: 150 },
    });
    fireEvent.change(screen.getByRole("slider", { name: "Volume" }), { target: { value: "40" } });
    expect(update).toHaveBeenLastCalledWith({
      readAloud: { ...settings.readAloud, volumePercent: 40 },
    });
  });

  it("says when the voice speaks another language than the app", async () => {
    const readAloud = { ...settings.readAloud, voice: "mock-de" };
    render(<ReadAloudCard settings={{ ...settings, readAloud }} update={vi.fn()} />);
    expect(
      await screen.findByText(
        "This voice speaks German (Germany). Messages in other languages may sound wrong.",
      ),
    ).toBeVisible();
  });

  it("says when the chosen voice is gone and the default speaks", async () => {
    const readAloud = { ...settings.readAloud, voice: "uninstalled" };
    render(<ReadAloudCard settings={{ ...settings, readAloud }} update={vi.fn()} />);
    expect(await screen.findByText(/not installed any more/)).toBeVisible();
    expect(screen.getByRole("combobox", { name: "Voice" })).toHaveTextContent("System default");
  });

  it("speaks the sample sentence on Test, also while off", () => {
    const test = vi.spyOn(api, "readAloudTest");
    render(<ReadAloudCard settings={settings} update={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Test" }));
    expect(test).toHaveBeenCalledWith("This is how Mumcord reads messages aloud.");
  });

  it("disables the switch with the reason and checks again", async () => {
    const check = vi
      .spyOn(api, "readAloudCheck")
      .mockResolvedValueOnce({
        status: { availability: "notInstalled", silenced: null, speaking: null, waiting: [] },
        voices: [],
        screenReader: false,
      })
      .mockResolvedValueOnce({
        status: { availability: "noVoice", silenced: null, speaking: null, waiting: [] },
        voices: [],
        screenReader: false,
      })
      .mockResolvedValue({
        status: { availability: "available", silenced: null, speaking: null, waiting: [] },
        voices: [],
        screenReader: false,
      });
    render(<ReadAloudCard settings={settings} update={vi.fn()} />);
    expect(await screen.findByText(/Speech Dispatcher\), which was not found/)).toBeVisible();
    expect(screen.getByRole("switch", { name: "Read aloud" })).toBeDisabled();
    expect(screen.queryByRole("group", { name: "What to read" })).toBeNull();
    fireEvent.click(await checkAgainButton());
    expect(await screen.findByText(/running but has no voice/)).toBeVisible();
    fireEvent.click(await checkAgainButton());
    expect(await screen.findByRole("group", { name: "What to read" })).toBeVisible();
    expect(screen.getByRole("switch", { name: "Read aloud" })).toBeEnabled();
    expect(check).toHaveBeenCalledTimes(3);
  });
});
