import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type Settings } from "../../../api";
import { chooseOption } from "../../../components/SelectTestUtils";
import { applyLanguage } from "../../../i18n";
import { RemoteControlCard } from "./RemoteControlCard";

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
  setApi(undefined);
});

const REASON = "Turn on 'Allow remote control' first";
const HAS_REASON = /Turn on 'Allow remote control' first/u;

function rows() {
  return {
    main: screen.getByRole("switch", { name: "Allow remote control" }),
    microphone: screen.getByRole("switch", {
      name: "Allow remote commands to open the microphone",
    }),
    limit: screen.getByRole("combobox", { name: "Stop remote push-to-talk after" }),
    notice: screen.getByRole("switch", {
      name: "Show a notice when a remote command opens the microphone",
    }),
  };
}

describe("RemoteControlCard", () => {
  it("starts with both switches off and the indented rows disabled, saying why", async () => {
    render(<RemoteControlCard settings={settings} update={vi.fn()} />);
    const { main, microphone, limit, notice } = rows();
    expect(main).not.toBeChecked();
    expect(main).toBeEnabled();
    expect(main).toHaveAccessibleDescription(/Never over the network\.$/u);
    expect(microphone).not.toBeChecked();
    expect(notice).toBeChecked();
    expect(limit).toHaveTextContent("2 minutes");
    for (const row of [microphone, limit, notice]) {
      expect(row).toBeDisabled();
      expect(row).toHaveAccessibleDescription(HAS_REASON);
    }
    expect(microphone).toHaveAccessibleDescription(
      `Needed for "unmute", "undeafen" and push-to-talk from outside. Without it, remote commands can mute and deafen you but never make you audible. ${REASON}`,
    );
    expect(await screen.findByText("Command line: not available")).toBeInTheDocument();
  });

  it("saves the main switch and enables the rows once it is on", async () => {
    const update = vi.fn();
    const { rerender } = render(<RemoteControlCard settings={settings} update={update} />);
    fireEvent.click(rows().main);
    expect(update).toHaveBeenCalledWith({ remoteControl: true });

    const on = { ...settings, remoteControl: true };
    await act(async () => {
      await api.settingsUpdate(on);
    });
    rerender(<RemoteControlCard settings={on} update={update} />);
    const { microphone, limit, notice } = rows();
    for (const row of [microphone, limit, notice]) {
      expect(row).toBeEnabled();
      expect(row).not.toHaveAccessibleDescription(HAS_REASON);
    }
    expect(await screen.findByText("Command line: ready")).toBeInTheDocument();

    fireEvent.click(microphone);
    expect(update).toHaveBeenCalledWith({ remoteControlMicrophone: true });
    fireEvent.click(notice);
    expect(update).toHaveBeenCalledWith({ remoteControlNotice: false });
    chooseOption(limit, "30 seconds");
    expect(update).toHaveBeenCalledWith({ remoteTalkLimitSecs: 30 });
  });

  it("offers the five limits in words", () => {
    render(<RemoteControlCard settings={{ ...settings, remoteControl: true }} update={vi.fn()} />);
    fireEvent.click(rows().limit);
    expect(screen.getAllByRole("option").map((option) => option.textContent)).toEqual([
      "30 seconds",
      "1 minute",
      "2 minutes",
      "5 minutes",
      "10 minutes",
    ]);
  });

  it("follows the engine's state event", async () => {
    render(<RemoteControlCard settings={settings} update={vi.fn()} />);
    await screen.findByText("Command line: not available");
    act(() => {
      api.mock.emit("remoteControlState", {
        commandLineReady: true,
        dbusReady: true,
        talkHeld: false,
      });
    });
    expect(screen.getByTestId("remote-control-status")).toHaveTextContent("Command line: ready");
    expect(screen.getByTestId("remote-control-status")).toHaveTextContent("D-Bus: ready");
    act(() => {
      api.mock.emit("remoteControlState", {
        commandLineReady: false,
        dbusReady: false,
        talkHeld: false,
      });
    });
    expect(screen.getByTestId("remote-control-status")).toHaveTextContent(
      "Command line: not available",
    );
    expect(screen.getByTestId("remote-control-status")).toHaveTextContent("D-Bus: not available");
  });

  it("opens the page for scripters in the browser", () => {
    const open = vi.spyOn(api, "openLink");
    render(<RemoteControlCard settings={settings} update={vi.fn()} />);
    fireEvent.click(
      screen.getByRole("button", { name: "How to use remote control, opens in your browser" }),
    );
    expect(open).toHaveBeenCalledWith(
      "https://github.com/Mumcord/mumcord/blob/main/docs/remote-control.md",
    );
  });

  it("leaves D-Bus out where the system has none", () => {
    render(<RemoteControlCard settings={settings} update={vi.fn()} />);
    act(() => {
      api.mock.emit("remoteControlState", {
        commandLineReady: true,
        dbusReady: null,
        talkHeld: false,
      });
    });
    expect(screen.getByTestId("remote-control-status")).not.toHaveTextContent("D-Bus");
  });

  it("puts every control in the tab order, in reading order", () => {
    render(<RemoteControlCard settings={{ ...settings, remoteControl: true }} update={vi.fn()} />);
    const { main, microphone, limit, notice } = rows();
    const focusable = [main, microphone, limit, notice];
    for (const control of focusable) expect(control.tabIndex).toBe(0);
    for (let i = 1; i < focusable.length; i += 1) {
      const before = focusable[i - 1];
      const after = focusable[i];
      if (before === undefined || after === undefined) throw new Error("missing control");
      expect(before.compareDocumentPosition(after) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
  });
});
