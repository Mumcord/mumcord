import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../../api";
import { PreferencesContext, type Preferences } from "../../../app/preferences";
import { fakeView } from "../../../app/testView";
import { ViewContext } from "../../../app/view";
import { applyLanguage } from "../../../i18n";
import { axeViolations } from "../../../test/axe";
import { SettingsScreen } from "../SettingsScreen";
import { RECORD_TIMEOUT_MS } from "./HotkeyRow";

let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  setApi(undefined);
});

async function openHotkeys() {
  const preferences: Preferences = {
    theme: "system",
    resolvedTheme: "dark",
    language: "en",
    chatDisplay: "cozy",
    linkPreviews: true,
    hideEmptyChannels: false,
    talkingFirst: false,
    showWeakConnectionIcon: true,
    lowLatency: false,
    listenDuckingPercent: 30,
    applySettings: vi.fn(),
  };
  const view = render(
    <PreferencesContext.Provider value={preferences}>
      <ViewContext.Provider value={fakeView()}>
        <main aria-label="Settings test">
          <SettingsScreen />
        </main>
      </ViewContext.Provider>
    </PreferencesContext.Provider>,
  );
  fireEvent.click(await screen.findByRole("tab", { name: "Microphone" }));
  await screen.findByRole("heading", { name: "Actions" });
  // The hotkeys sit in the page's collapsed "Advanced" fold (#1117).
  fireEvent.click(screen.getByText("Advanced"));
  return view;
}

/** The key field of an action; its accessible name is the action plus the key. */
function field(action: string) {
  return screen.getByRole("button", { name: new RegExp(`^${action}`) });
}

/** The whole row of an action, defaults and notes included. */
function row(action: string) {
  const element = field(action).closest(".hotkey-row");
  if (element === null) throw new Error(`no row for ${action}`);
  return element as HTMLElement;
}

function press(target: HTMLElement, code: string, modifiers: { ctrlKey?: boolean } = {}) {
  fireEvent.keyDown(target, { code, key: code, ...modifiers });
}

function record(action: string, code: string, modifiers: { ctrlKey?: boolean } = {}) {
  const button = field(action);
  fireEvent.click(button);
  expect(button).toHaveTextContent("Press a key combination…");
  press(button, code, modifiers);
}

// These tests render big lists and pass in seconds alone, but can exceed the default 5 s timeout
// when the whole suite runs in parallel on a loaded machine.
describe("Settings → Microphone → Advanced → Hotkeys (#64)", { timeout: 30_000 }, () => {
  it("shows a default under every action and works in the background by default", async () => {
    const { container } = await openHotkeys();
    // No key is stored: the fields show the defaults (issue #584).
    expect(field("Mute / unmute microphone")).toHaveTextContent("Ctrl+Shift+M");
    expect(field("Deafen / undeafen")).toHaveTextContent("Ctrl+Shift+D");
    expect(field("Show / hide member column")).toHaveTextContent("Ctrl+Shift+U");
    expect(field("Open quick settings")).toHaveTextContent("Ctrl+,");
    for (const action of [
      "Push-to-talk",
      "Join / leave voice",
      "Switch voice server",
      "Back to previous channel",
      "Toggle positional audio",
      "Open positional audio viewer",
      "Open Mumcord",
    ]) {
      expect(field(action)).toHaveTextContent("Not set");
    }
    for (const action of [
      "Push-to-talk",
      "Join / leave voice",
      "Switch voice server",
      "Open Mumcord",
    ]) {
      expect(within(row(action)).getByText("Default: none")).toBeVisible();
    }
    expect(
      within(row("Mute / unmute microphone")).getByText("Default: Ctrl + Shift + M"),
    ).toBeVisible();
    // Ctrl+Shift+N is the notification centre, so DND reports its default instead of binding it.
    expect(
      within(row("Toggle Do Not Disturb")).getByText(
        "Not active: it is Mumcord's own shortcut for the notification centre.",
      ),
    ).toBeVisible();
    expect(
      screen.getByRole("switch", { name: /Work while Mumcord is in the background/ }),
    ).toBeChecked();
    expect(screen.getByRole("button", { name: 'Add "switch to channel" shortcut' })).toBeVisible();
    expect(await axeViolations(container)).toEqual([]);
  });

  it("records a key combination and saves it", async () => {
    const update = vi.spyOn(api, "settingsUpdate");
    await openHotkeys();
    record("Mute / unmute microphone", "F7", { ctrlKey: true });
    await waitFor(() => {
      expect(update).toHaveBeenLastCalledWith(
        expect.objectContaining({ hotkeys: [{ key: "Ctrl+F7", action: { kind: "toggleMute" } }] }),
      );
    });
    await waitFor(() => {
      expect(field("Mute / unmute microphone")).toHaveAccessibleName(
        "Mute / unmute microphone Ctrl + F7",
      );
    });
    // "Use default" drops the own key again; the default is back in the field (issue #584).
    fireEvent.click(screen.getByRole("button", { name: "Use default" }));
    await waitFor(() => {
      expect(update).toHaveBeenLastCalledWith(expect.objectContaining({ hotkeys: [] }));
    });
    await waitFor(() => {
      expect(field("Mute / unmute microphone")).toHaveAccessibleName(
        "Mute / unmute microphone Ctrl + Shift + M",
      );
    });
  });

  it("saves the camera hotkey as its own setting (FR-8.20)", async () => {
    const update = vi.spyOn(api, "settingsUpdate");
    await openHotkeys();
    record("Turn camera on / off", "F9", { ctrlKey: true });
    await waitFor(() => {
      expect(update).toHaveBeenLastCalledWith(
        expect.objectContaining({ cameraHotkey: "Ctrl+F9", hotkeys: [] }),
      );
    });
    fireEvent.click(await screen.findByRole("button", { name: "Use default" }));
    await waitFor(() => {
      expect(update).toHaveBeenLastCalledWith(expect.objectContaining({ cameraHotkey: null }));
    });
  });

  it("shows a conflict and can assign the key here, clearing the other", async () => {
    const update = vi.spyOn(api, "settingsUpdate");
    await openHotkeys();
    record("Mute / unmute microphone", "F7", { ctrlKey: true });
    await waitFor(() => {
      expect(update).toHaveBeenCalledTimes(1);
    });
    record("Deafen / undeafen", "F7", { ctrlKey: true });
    const alert = (await screen.findByText("Conflict.")).closest<HTMLElement>("[role='alert']");
    if (alert === null) throw new Error("conflict is not announced");
    expect(alert).toHaveTextContent(
      'Conflict. This combination is already used by "Mute / unmute microphone".',
    );
    expect(update).toHaveBeenCalledTimes(1);
    fireEvent.click(within(alert).getByRole("button", { name: "Assign here" }));
    await waitFor(() => {
      expect(update).toHaveBeenLastCalledWith(
        expect.objectContaining({
          hotkeys: [{ key: "Ctrl+F7", action: { kind: "toggleDeafen" } }],
        }),
      );
    });
  });

  it("reports the camera hotkey as a conflict and frees it on Assign here", async () => {
    const update = vi.spyOn(api, "settingsUpdate");
    await openHotkeys();
    record("Turn camera on / off", "F9", { ctrlKey: true });
    await waitFor(() => {
      expect(update).toHaveBeenCalledTimes(1);
    });
    record("Mute / unmute microphone", "F9", { ctrlKey: true });
    const alert = (await screen.findByText("Conflict.")).closest<HTMLElement>("[role='alert']");
    if (alert === null) throw new Error("conflict is not announced");
    expect(alert).toHaveTextContent(
      'Conflict. This combination is already used by "Turn camera on / off".',
    );
    fireEvent.click(within(alert).getByRole("button", { name: "Assign here" }));
    await waitFor(() => {
      expect(update).toHaveBeenLastCalledWith(
        expect.objectContaining({
          cameraHotkey: null,
          hotkeys: [{ key: "Ctrl+F9", action: { kind: "toggleMute" } }],
        }),
      );
    });
  });

  it("warns when the camera hotkey could not be registered", async () => {
    vi.spyOn(api, "hotkeysStatus").mockResolvedValue({
      mode: "global",
      failed: [],
      cameraFailed: true,
    });
    await openHotkeys();
    expect(
      await screen.findByText(
        "This shortcut could not be registered. Another app or your desktop may already use it.",
      ),
    ).toBeVisible();
  });

  it("refuses Mumcord's own shortcuts without an assign button", async () => {
    const update = vi.spyOn(api, "settingsUpdate");
    await openHotkeys();
    const button = field("Toggle Do Not Disturb");
    fireEvent.click(button);
    fireEvent.keyDown(button, { code: "KeyU", key: "U", ctrlKey: true, shiftKey: true });
    const alert = await screen.findByText(/own shortcut for showing and hiding the member column/);
    expect(alert.closest("[role='alert']")).not.toBeNull();
    expect(screen.queryByRole("button", { name: "Assign here" })).toBeNull();
    expect(update).not.toHaveBeenCalled();
  });

  it("Esc cancels, Backspace clears, and recording stops after five seconds", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await openHotkeys();
    const button = field("Open Mumcord");
    fireEvent.click(button);
    press(button, "Escape");
    expect(button).toHaveTextContent("Not set");

    fireEvent.click(button);
    expect(screen.getByText(/Recording stops after 5 seconds/)).toBeVisible();
    act(() => {
      vi.advanceTimersByTime(RECORD_TIMEOUT_MS);
    });
    expect(button).toHaveTextContent("Not set");
  });

  it("resets all hotkeys", async () => {
    const update = vi.spyOn(api, "settingsUpdate");
    await openHotkeys();
    expect(screen.getByRole("button", { name: "Reset all hotkeys" })).toBeDisabled();
    record("Open Mumcord", "F8", { ctrlKey: true });
    const reset = screen.getByRole("button", { name: "Reset all hotkeys" });
    await waitFor(() => {
      expect(reset).toBeEnabled();
    });
    fireEvent.click(reset);
    await waitFor(() => {
      expect(update).toHaveBeenLastCalledWith(expect.objectContaining({ hotkeys: [] }));
    });
  });

  it("lists whisper target keys and changes them (#67)", async () => {
    await api.whisperTargetsSave([
      {
        id: "t1",
        name: "Raid leads",
        receivers: { kind: "people", names: ["Maya", "Priya"] },
        hotkey: "F9",
      },
    ]);
    const save = vi.spyOn(api, "whisperTargetsSave");
    await openHotkeys();
    // The Whisper & shout card on the same page lists the target too.
    const card = screen.getByRole("region", { name: "Hotkeys" });
    const row = await within(card).findByRole("button", { name: /^Raid leads/ });
    expect(row).toHaveAccessibleName("Raid leads F9");
    expect(within(card).getByText("2 people · whisper")).toBeVisible();
    fireEvent.click(row);
    fireEvent.keyDown(row, { code: "F10", key: "F10" });
    await waitFor(() => {
      expect(save).toHaveBeenLastCalledWith([expect.objectContaining({ id: "t1", hotkey: "F10" })]);
    });
  });

  it("links to the compatibility mode switch when the desktop offers no global shortcuts", async () => {
    vi.spyOn(api, "hotkeysStatus").mockResolvedValue({
      mode: "unavailable",
      failed: [],
      cameraFailed: false,
    });
    vi.spyOn(api, "pttSession").mockResolvedValue({
      waylandDesktop: true,
      compatibilityActive: false,
      kde: false,
    });
    await openHotkeys();
    fireEvent.click(await screen.findByRole("button", { name: "Use compatibility mode (X11)" }));
    await waitFor(() => {
      expect(screen.getByRole("switch", { name: /Compatibility mode/ })).toHaveFocus();
    });
  });

  it("explains the foreground-only mode when switched off", async () => {
    await openHotkeys();
    fireEvent.click(
      screen.getByRole("switch", { name: /Work while Mumcord is in the background/ }),
    );
    expect(
      await screen.findByText("Shortcuts only work while the Mumcord window is in front."),
    ).toBeVisible();
  });
});
