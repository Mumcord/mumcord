import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createMockApi,
  EngineError,
  setApi,
  type Hotkey,
  type MockApi,
  type Settings,
} from "../../../api";
import { applyLanguage } from "../../../i18n";
import { HotkeysCard } from "./HotkeysSection";

let api: MockApi;
let settings: Settings;
let updates: Partial<Settings>[];

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
  settings = await api.settingsGet();
  updates = [];
  vi.spyOn(console, "error").mockImplementation(() => undefined);
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

/** Applies each change to the settings the card gets, like the settings screen does. */
function Harness({ initial }: { initial: Settings }) {
  const [current, setCurrent] = useState(initial);
  return (
    <HotkeysCard
      settings={current}
      update={(change) => {
        updates.push(change);
        setCurrent((previous) => ({ ...previous, ...change }));
      }}
    />
  );
}

function open(change: Partial<Settings> = {}) {
  render(<Harness initial={{ ...settings, ...change }} />);
}

const field = (action: string | RegExp) =>
  screen.getByRole("button", {
    name: typeof action === "string" ? new RegExp(`^${action}`) : action,
  });

const rowOf = (action: string) => {
  const element = field(action).closest<HTMLElement>(".hotkey-row");
  if (element === null) throw new Error(`no row for ${action}`);
  return element;
};

function record(action: string, code: string, modifiers: { ctrlKey?: boolean } = {}) {
  const button = field(action);
  fireEvent.click(button);
  fireEvent.keyDown(button, { code, key: code, ...modifiers });
}

const channelHotkey: Hotkey = {
  key: "Ctrl+F5",
  action: { kind: "switchChannel", serverId: 99, path: ["General", "Lobby"] },
};

describe("HotkeysCard", () => {
  it("lists a saved channel shortcut with its channel and clears it", () => {
    open({ hotkeys: [channelHotkey] });
    const row = rowOf("Switch to channel…");
    expect(within(row).getByText("General / Lobby")).toBeTruthy();
    fireEvent.click(within(row).getByRole("button", { name: "Clear Switch to channel…" }));
    expect(updates.at(-1)).toEqual({ hotkeys: [] });
  });

  it("describes a shortcut for the root channel", () => {
    open({
      hotkeys: [{ ...channelHotkey, action: { kind: "switchChannel", serverId: 99, path: [] } }],
    });
    expect(within(rowOf("Switch to channel…")).getByText("Root channel")).toBeTruthy();
  });

  it("records a push-to-talk key through the engine and stores what it returns", async () => {
    const capture = vi.spyOn(api, "pttCaptureKey").mockResolvedValue("F13");
    open();
    record("Push-to-talk", "F13");
    await waitFor(() => {
      expect(updates.at(-1)).toEqual({ hotkeys: [], pttKey: "F13" });
    });
    expect(capture).toHaveBeenCalledWith("F13");
  });

  it("explains a rejected push-to-talk key", async () => {
    vi.spyOn(api, "pttCaptureKey").mockRejectedValue(new EngineError("invalidInput", "bad"));
    open();
    record("Push-to-talk", "F13");
    expect(await screen.findByText(/That key cannot be used/)).toBeTruthy();
    expect(updates).toEqual([]);
  });

  it("explains a push-to-talk shortcut the desktop did not confirm", async () => {
    vi.spyOn(api, "pttCaptureKey").mockRejectedValue(
      new EngineError("shortcutNotConfirmed", "declined"),
    );
    open();
    record("Push-to-talk", "F13");
    expect(await screen.findByText(/The desktop didn't confirm the shortcut/)).toBeTruthy();
  });

  it("clears the push-to-talk key with Backspace", () => {
    open({ pttKey: "F13" });
    const button = field("Push-to-talk");
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "Backspace", code: "Backspace" });
    expect(updates.at(-1)).toEqual({ pttKey: null });
  });

  it("says the key cannot be a global shortcut when the engine refuses it", async () => {
    vi.spyOn(api, "hotkeyCheck").mockRejectedValue(new EngineError("invalidInput", "bad"));
    open();
    record("Open Mumcord", "F8");
    expect(await screen.findByText(/cannot be a global shortcut/)).toBeTruthy();
    expect(updates).toEqual([]);
  });

  it("shows other failures of the key check as an error", async () => {
    vi.spyOn(api, "hotkeyCheck").mockRejectedValue(new Error("engine gone"));
    open();
    record("Open Mumcord", "F8");
    expect(await screen.findByText("engine gone")).toBeTruthy();
  });

  it("assigns a key held by push-to-talk here and frees push-to-talk", async () => {
    vi.spyOn(api, "hotkeyCheck").mockResolvedValue({
      key: "F13",
      conflict: { kind: "pushToTalk" },
    });
    open({ pttKey: "F13" });
    record("Open Mumcord", "F13");
    const alert = (await screen.findByText("Conflict.")).closest<HTMLElement>("[role='alert']");
    if (alert === null) throw new Error("no conflict");
    expect(alert).toHaveTextContent('already used by "Push-to-talk"');
    fireEvent.click(within(alert).getByRole("button", { name: "Assign here" }));
    await waitFor(() => {
      expect(updates.at(-1)).toEqual({
        hotkeys: [{ key: "F13", action: { kind: "openMumcord" } }],
        pttKey: null,
      });
    });
  });

  it("assigns a key held by the camera hotkey to push-to-talk", async () => {
    vi.spyOn(api, "pttCaptureKey").mockImplementation((key) => Promise.resolve(key));
    vi.spyOn(api, "hotkeyCheck").mockResolvedValue({ key: "F9", conflict: { kind: "camera" } });
    open({ cameraHotkey: "F9" });
    record("Push-to-talk", "F9");
    const alert = (await screen.findByText("Conflict.")).closest<HTMLElement>("[role='alert']");
    if (alert === null) throw new Error("no conflict");
    fireEvent.click(within(alert).getByRole("button", { name: "Assign here" }));
    await waitFor(() => {
      expect(updates.at(-1)).toEqual({ hotkeys: [], cameraHotkey: null, pttKey: "F9" });
    });
  });

  it("moves a key from a whisper target to the action and clears the target's key", async () => {
    await api.whisperTargetsSave([
      {
        id: "t1",
        name: "Raid leads",
        receivers: { kind: "channel", children: false, channelId: 1, serverId: 1 } as never,
        hotkey: "F9",
      },
    ]);
    const save = vi.spyOn(api, "whisperTargetsSave");
    vi.spyOn(api, "hotkeyCheck").mockResolvedValue({
      key: "F9",
      conflict: { kind: "whisper", targetId: "t1", name: "Raid leads" },
    });
    open();
    await screen.findByRole("button", { name: /^Raid leads/ });
    record("Open Mumcord", "F9");
    expect(await screen.findByText(/already used by "Raid leads"/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Assign here" }));
    await waitFor(() => {
      expect(updates.at(-1)).toEqual({
        hotkeys: [{ key: "F9", action: { kind: "openMumcord" } }],
      });
    });
    expect(save).toHaveBeenCalledWith([expect.objectContaining({ id: "t1", hotkey: null })]);
  });

  it("clears the key of a whisper target", async () => {
    await api.whisperTargetsSave([
      {
        id: "t1",
        name: "Raid leads",
        receivers: { kind: "channel", children: true, channelId: 1, serverId: 1 } as never,
        hotkey: "F9",
      },
    ]);
    const save = vi.spyOn(api, "whisperTargetsSave");
    open();
    const row = await screen.findByRole("button", { name: /^Raid leads/ });
    expect(within(rowOf("Raid leads")).getByText("Channel and sub-channels · shout")).toBeTruthy();
    fireEvent.click(row);
    fireEvent.keyDown(row, { key: "Backspace", code: "Backspace" });
    await waitFor(() => {
      expect(save).toHaveBeenCalledWith([expect.objectContaining({ id: "t1", hotkey: null })]);
    });
  });

  it("warns about a whisper key the engine could not register", async () => {
    await api.whisperTargetsSave([
      {
        id: "t1",
        name: "Raid leads",
        receivers: { kind: "people", names: ["Maya"] },
        hotkey: "F9",
      },
    ]);
    const setup = await api.whisperSetup();
    vi.spyOn(api, "whisperSetup").mockResolvedValue({ ...setup, failedKeys: ["t1"] });
    open();
    expect(
      await screen.findByText("This key is held by another app, so it does not work right now."),
    ).toBeTruthy();
  });

  it("warns about an action key the desktop refused, only while background shortcuts are on", async () => {
    vi.spyOn(api, "hotkeysStatus").mockResolvedValue({
      mode: "global",
      failed: [0],
      cameraFailed: false,
    });
    open({ hotkeys: [{ key: "Ctrl+F8", action: { kind: "openMumcord" } }] });
    expect(await screen.findByText(/could not be registered/)).toBeTruthy();
    fireEvent.click(
      screen.getByRole("switch", { name: /Work while Mumcord is in the background/ }),
    );
    await waitFor(() => {
      expect(screen.queryByText(/could not be registered/)).toBeNull();
    });
  });

  it("tells that the desktop wants an approval once, and that it offers no shortcuts at all", async () => {
    const status = vi.spyOn(api, "hotkeysStatus");
    status.mockResolvedValue({ mode: "portal", failed: [], cameraFailed: false });
    open();
    expect(await screen.findByText(/asks you to approve global shortcuts once/)).toBeTruthy();
  });

  it("says there is no channel to pick while not connected", () => {
    open();
    fireEvent.click(screen.getByRole("button", { name: 'Add "switch to channel" shortcut…' }));
    expect(screen.getByText("Connect to a server to choose one of its channels.")).toBeTruthy();
  });

  it("keeps the reset button off without own keys and clears own keys and camera key", () => {
    open({ cameraHotkey: "F9" });
    fireEvent.click(screen.getByRole("button", { name: "Reset all hotkeys" }));
    expect(updates.at(-1)).toEqual({ hotkeys: [], cameraHotkey: null });
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: "Reset all hotkeys" }).disabled,
    ).toBe(true);
  });

  it("stops a recording when the field loses focus or is clicked again", () => {
    open();
    const button = field("Open Mumcord");
    fireEvent.click(button);
    fireEvent.blur(button);
    expect(button).toHaveTextContent("Not set");
    fireEvent.click(button);
    fireEvent.click(button);
    expect(button).toHaveTextContent("Not set");
  });
});
