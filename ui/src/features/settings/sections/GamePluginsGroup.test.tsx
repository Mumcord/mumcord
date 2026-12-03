import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createMockApi,
  EngineError,
  setApi,
  type GamePlugin,
  type GamePlugins,
  type MockApi,
} from "../../../api";
import { applyLanguage } from "../../../i18n";
import { axeViolations } from "../../../test/axe";
import { GamePluginsGroup } from "./GamePluginsGroup";

let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

const SHA = "3f9a12c4".padEnd(60, "0") + "8b01";

function plugin(fields: Partial<GamePlugin>): GamePlugin {
  return {
    id: "gtav",
    name: "Grand Theft Auto V",
    version: "1.0.0",
    fileName: "libgtav.so",
    folder: "/usr/lib/mumble/plugins",
    folderKind: "mumbleInstallation",
    protected: true,
    size: 2048,
    sha256: SHA,
    origin: "confirmed",
    updatedByInstallation: false,
    enabled: false,
    state: "off",
    ...fields,
  };
}

function list(plugins: GamePlugin[], fields: Partial<GamePlugins> = {}): GamePlugins {
  return { plugins, notice: false, disabledForRun: false, ...fields };
}

describe("GamePluginsGroup", () => {
  it("lists a file that never ran under its id, with file and folder kind (AC-19.50)", async () => {
    render(<GamePluginsGroup />);
    expect(screen.getByRole("button", { name: "More information: Game plugins" })).toHaveAttribute(
      "data-tooltip",
      expect.stringMatching(/anti-cheat/),
    );
    const toggle = await screen.findByRole("switch", { name: "gtav" });
    expect(toggle).not.toBeChecked();
    expect(toggle).toHaveAccessibleDescription(
      "libgtav.so · Mumble installation, protected · gtav has not run yet. Turning it on asks you to confirm its file first.",
    );
  });

  it("asks once for the file before it first runs (AC-19.51, FR-19.88)", async () => {
    const cancel = vi.spyOn(api, "gamePluginConsentCancel");
    const setEnabled = vi.spyOn(api, "gamePluginSetEnabled");
    render(<GamePluginsGroup />);
    fireEvent.click(await screen.findByRole("switch", { name: "gtav" }));
    const dialog = await screen.findByRole("dialog", { name: 'Turn on the game plugin "gtav"?' });
    expect(within(dialog).getByText("libgtav.so")).toBeInTheDocument();
    expect(
      within(dialog).getByText("/usr/lib/mumble/plugins (Mumble installation, protected)"),
    ).toBeInTheDocument();
    expect(within(dialog).getByText(/anti-cheat/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Cancel" })).toHaveFocus();
    const turnOn = within(dialog).getByRole("button", { name: "Turn on" });
    expect(turnOn).toBeDisabled();

    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(cancel).toHaveBeenCalledOnce();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByRole("switch", { name: "gtav" })).not.toBeChecked();
    expect(setEnabled).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("switch", { name: "gtav" }));
    const again = await screen.findByRole("dialog");
    fireEvent.click(
      within(again).getByRole("checkbox", { name: "I trust where this file came from" }),
    );
    fireEvent.click(within(again).getByRole("button", { name: "Turn on" }));
    // After its first start the row shows the name the plugin reported.
    expect(await screen.findByRole("switch", { name: "Grand Theft Auto V" })).toBeChecked();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("switches an approved plugin without asking", async () => {
    vi.spyOn(api, "gamePluginsList").mockResolvedValue(list([plugin({})]));
    const setEnabled = vi
      .spyOn(api, "gamePluginSetEnabled")
      .mockResolvedValue(list([plugin({ enabled: true, state: "on" })]));
    render(<GamePluginsGroup />);
    fireEvent.click(await screen.findByRole("switch", { name: "Grand Theft Auto V" }));
    expect(setEnabled).toHaveBeenCalledWith("gtav", true);
    expect(await screen.findByRole("switch", { name: "Grand Theft Auto V" })).toBeChecked();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("names every state and keeps incompatible and managed plugins off (section 16.6)", async () => {
    vi.spyOn(api, "gamePluginsList").mockResolvedValue(
      list([
        plugin({ id: "a", name: "A", enabled: true, state: "deliveringPositions" }),
        plugin({ id: "b", name: "B", state: "changed" }),
        plugin({ id: "c", name: "C", state: "stoppedAfterCrash" }),
        plugin({ id: "d", name: "D", state: "notResponding" }),
        plugin({ id: "e", name: "E", state: "cannotLoad" }),
        plugin({ id: "f", name: "F", state: "incompatible" }),
        plugin({ id: "g", name: null, state: "managedElsewhere" }),
        plugin({ id: "h", name: "H", enabled: true, state: "on", updatedByInstallation: true }),
      ]),
    );
    render(<GamePluginsGroup />);
    await screen.findByRole("switch", { name: "A" });
    for (const text of [
      "Delivering positions",
      "Changed since you approved it",
      "Stopped after a crash",
      "Not responding",
      "Cannot be loaded",
      "Incompatible",
      "Managed under Plugins → Mumble plugins",
    ]) {
      expect(screen.getByText(text)).toBeInTheDocument();
    }
    expect(screen.getByRole("switch", { name: "F" })).toBeDisabled();
    expect(screen.getByRole("switch", { name: "g" })).toBeDisabled();
    expect(screen.getByRole("switch", { name: "C" })).toBeEnabled();
    expect(screen.getByRole("switch", { name: "H" })).toHaveAccessibleDescription(
      /Updated by your Mumble installation/,
    );
    expect(screen.getByRole("switch", { name: "C" })).toHaveAccessibleDescription(
      /C stopped after a crash and was turned off/,
    );
  });

  it("shows the full fingerprint, folder and approval in the details", async () => {
    vi.spyOn(api, "gamePluginsList").mockResolvedValue(list([plugin({ origin: "carriedOver" })]));
    render(<GamePluginsGroup />);
    fireEvent.click(await screen.findByRole("button", { name: "Details Grand Theft Auto V" }));
    expect(screen.getByText("Folder: /usr/lib/mumble/plugins")).toBeInTheDocument();
    expect(screen.getByText("Carried over from before the update.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Copy/ })).toBeInTheDocument();
  });

  it("shows the information line once until Got it (FR-19.103)", async () => {
    api.mock.setGamePluginsNotice(true);
    const dismiss = vi.spyOn(api, "gamePluginsNoticeDismiss");
    render(<GamePluginsGroup />);
    expect(await screen.findByText(/now run in their own helper process/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Got it" }));
    expect(dismiss).toHaveBeenCalledOnce();
    expect(screen.queryByText(/now run in their own helper process/)).not.toBeInTheDocument();
    expect((await api.gamePluginsList()).notice).toBe(false);
  });

  it("says when this run was started without native plugins (FR-19.90)", async () => {
    api.mock.setMumblePluginsDisabledForRun(true);
    render(<GamePluginsGroup />);
    expect(await screen.findByText(/started with --no-mumble-plugins/)).toBeInTheDocument();
  });

  it("follows changes the engine reports", async () => {
    render(<GamePluginsGroup />);
    await screen.findByRole("switch", { name: "gtav" });
    act(() => {
      api.mock.setGamePluginManagedElsewhere("gtav", true);
    });
    expect(await screen.findByText("Managed under Plugins → Mumble plugins")).toBeInTheDocument();
    expect(screen.getByRole("switch", { name: "gtav" })).toBeDisabled();
  });

  it("refuses to switch on a plugin that is managed elsewhere or unconfirmed in the mock, like the app", async () => {
    await expect(api.gamePluginSetEnabled("gtav", true)).rejects.toMatchObject({
      code: "invalidInput",
    });
    api.mock.setGamePluginManagedElsewhere("gtav", true);
    await expect(api.gamePluginSetEnabled("gtav", true)).rejects.toMatchObject({
      code: "invalidInput",
    });
  });

  it("says when no plugins are found and reports failures", async () => {
    vi.spyOn(api, "gamePluginsList").mockResolvedValue(list([]));
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(<GamePluginsGroup />);
    expect(await screen.findByText(/No game plugins found/)).toBeInTheDocument();

    vi.spyOn(api, "gamePluginsList").mockRejectedValue(new EngineError("internal", "stuck"));
    render(<GamePluginsGroup />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The game plugins could not be listed.",
    );
  });

  it("marks the group as beta (FR-19.99)", () => {
    render(<GamePluginsGroup />);
    const heading = screen.getByRole("heading", { name: /Game plugins/u });
    expect(within(heading).getByText("Beta")).toBeInTheDocument();
  });

  it("has no accessibility violations in the list and the dialog (AC-19.59)", async () => {
    api.mock.setGamePluginsNotice(true);
    const { container } = render(<GamePluginsGroup />);
    fireEvent.click(await screen.findByRole("switch", { name: "gtav" }));
    await screen.findByRole("dialog");
    expect(await axeViolations(container)).toEqual([]);
    expect(await axeViolations(document.body)).toEqual([]);
  });
});
