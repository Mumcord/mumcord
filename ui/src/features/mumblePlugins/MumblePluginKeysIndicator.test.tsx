import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type MumblePlugin } from "../../api";
import { applyLanguage } from "../../i18n";
import { setSettingsOpener } from "../settings/settingsOpener";
import { MumblePluginKeysIndicator } from "./MumblePluginKeysIndicator";

let api: MockApi;

function plugin(keyboard: boolean, status: MumblePlugin["status"] = "running"): MumblePlugin {
  return {
    id: "afk",
    reportedName: "AFK helper",
    bundleName: null,
    reportedVersion: "1.0.0",
    bundleVersion: null,
    author: null,
    description: null,
    apiVersion: "1.2.0",
    fileName: "libafk.so",
    size: 1,
    sha256: "00".repeat(32),
    abilities: {
      audio: false,
      keyboard: true,
      positional: false,
      pluginMessages: false,
      selfReportedUpdates: false,
    },
    status,
    enabled: status === "running",
    permissions: { act: false, messages: false, keyboard, positional: false, audio: false },
    audioConfirmed: false,
    audioTooSlow: false,
    deliveringPositions: false,
    updateUrl: null,
    sandbox: false,
    sandboxLimits: { files: "blocked", network: true, programs: true, reason: null },
  };
}

function setPlugins(plugins: MumblePlugin[]) {
  act(() => {
    api.mock.setMumblePlugins(plugins);
  });
}

const LABEL = "Mumble plugins receive your key presses: AFK helper";

/** Waits for the chip and for the key listener, which React attaches after the chip is drawn. */
async function untilListening(add: { mock: { calls: unknown[][] } }) {
  expect(await screen.findByRole("button", { name: LABEL })).toBeInTheDocument();
  await vi.waitFor(() => {
    expect(add.mock.calls.some(([type]) => type === "keyup")).toBe(true);
  });
}

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
  await api.settingsUpdate({ ...(await api.settingsGet()), mumblePluginsAllowed: true });
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
  setSettingsOpener(null);
});

describe("MumblePluginKeysIndicator (spec 19, section 17)", () => {
  it("is shown and forwards keys only while a running plugin has Keyboard on (AC-19.62, AC-19.63)", async () => {
    api.mock.setMumblePlugins([plugin(false)]);
    const send = vi.spyOn(api, "mumblePluginsKeyEvent");
    const add = vi.spyOn(window, "addEventListener");
    render(
      <div>
        <MumblePluginKeysIndicator className="chip" />
      </div>,
    );
    await act(async () => {
      await Promise.resolve();
    });
    expect(screen.queryByRole("button", { name: LABEL })).toBeNull();
    fireEvent.keyDown(document.body, { key: "a" });
    expect(send).not.toHaveBeenCalled();
    expect(add.mock.calls.some(([type]) => type === "keydown")).toBe(false);

    setPlugins([plugin(true)]);
    await untilListening(add);
    fireEvent.keyDown(document.body, { key: "a" });
    fireEvent.keyUp(document.body, { key: "a" });
    expect(send.mock.calls).toEqual([
      ["a", true],
      ["a", false],
    ]);

    setPlugins([plugin(true, "stoppedAfterCrash")]);
    await vi.waitFor(() => {
      expect(screen.queryByRole("button", { name: LABEL })).toBeNull();
    });
    fireEvent.keyDown(document.body, { key: "b" });
    expect(send).toHaveBeenCalledTimes(2);
  });

  it("never forwards keys typed into text fields or auto-repeats (AC-19.61)", async () => {
    api.mock.setMumblePlugins([plugin(true)]);
    const send = vi.spyOn(api, "mumblePluginsKeyEvent");
    const add = vi.spyOn(window, "addEventListener");
    render(
      <div>
        <MumblePluginKeysIndicator className="chip" />
        <input aria-label="Message" />
        <input type="password" aria-label="Password" />
        <textarea aria-label="Comment" />
        <button type="button">Join</button>
      </div>,
    );
    await untilListening(add);
    for (const field of [
      screen.getByLabelText("Message"),
      screen.getByLabelText("Password"),
      screen.getByLabelText("Comment"),
    ]) {
      fireEvent.keyDown(field, { key: "x" });
      fireEvent.keyUp(field, { key: "x" });
    }
    fireEvent.keyDown(document.body, { key: "y", repeat: true });
    expect(send).not.toHaveBeenCalled();
    fireEvent.keyDown(screen.getByRole("button", { name: "Join" }), { key: "F5" });
    expect(send.mock.calls).toEqual([["F5", true]]);
  });

  it("opens the Mumble plugins settings", async () => {
    api.mock.setMumblePlugins([plugin(true)]);
    const opener = vi.fn();
    setSettingsOpener(opener);
    render(<MumblePluginKeysIndicator className="chip" />);
    fireEvent.click(await screen.findByRole("button", { name: LABEL }));
    expect(opener).toHaveBeenCalledWith("plugins");
  });
});
