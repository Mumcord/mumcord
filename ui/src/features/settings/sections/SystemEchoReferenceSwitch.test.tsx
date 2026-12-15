import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type Settings } from "../../../api";
import type { SystemEchoReferenceStatus } from "../../../bindings/commands";
import { applyLanguage } from "../../../i18n";
import { getServerState, resetServerStore } from "../../channels/serverStore";
import { echoReferenceView } from "./echoReferenceLine";
import { SystemEchoReferenceSwitch } from "./SystemEchoReferenceSwitch";

const NAME = "Also remove other apps' sound";
const HEADPHONES = "With headphones you do not need this.";

let api: MockApi;
let settings: Settings;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi({ connectDelayMs: 0 });
  setApi(api);
  settings = await api.settingsGet();
});

afterEach(() => {
  vi.restoreAllMocks();
  resetServerStore();
  setApi(undefined);
});

function line(): HTMLElement {
  return screen.getByTestId("echo-reference-status");
}

/** Renders the row with the switch stored as `on` and the engine answering `status`. */
async function show(status: SystemEchoReferenceStatus | null, on = true) {
  if (status !== null) api.mock.setSystemEchoReferenceStatus(status);
  const update = vi.fn();
  const query = vi.spyOn(api, "systemEchoReferenceStatus");
  render(
    <SystemEchoReferenceSwitch
      settings={{ ...settings, systemEchoReference: on }}
      update={update}
    />,
  );
  await waitFor(() => {
    expect(query).toHaveBeenCalled();
  });
  await act(async () => {
    await Promise.resolve();
  });
  return { update, toggle: screen.getByRole("switch", { name: NAME }) };
}

describe("SystemEchoReferenceSwitch on macOS", () => {
  const EXPLANATION = /macOS will now ask whether Mumcord may record system audio/u;

  beforeEach(async () => {
    localStorage.clear();
    const info = await api.appInfo();
    vi.spyOn(api, "appInfo").mockResolvedValue({ ...info, os: "macos 15.1" });
  });

  afterEach(() => {
    localStorage.clear();
  });

  async function showOnMac() {
    const shown = await show({ state: "off", reason: null }, false);
    await waitFor(() => {
      expect(api.appInfo).toHaveBeenCalled();
    });
    await act(async () => {
      await Promise.resolve();
    });
    return shown;
  }

  it("explains the system prompt first; Cancel leaves the switch off and asks nothing", async () => {
    const ask = vi.spyOn(api, "systemEchoReferenceRequestPermission");
    const { toggle, update } = await showOnMac();
    fireEvent.click(toggle);
    expect(screen.getByText(EXPLANATION)).toBeInTheDocument();
    expect(update).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByText(EXPLANATION)).toBeNull();
    expect(update).not.toHaveBeenCalled();
    expect(ask).not.toHaveBeenCalled();
  });

  it("switches on and lets macOS ask after Continue, and explains only once", async () => {
    const ask = vi.spyOn(api, "systemEchoReferenceRequestPermission");
    const { toggle, update } = await showOnMac();
    fireEvent.click(toggle);
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(update).toHaveBeenCalledWith({ systemEchoReference: true });
    expect(ask).toHaveBeenCalledTimes(1);

    fireEvent.click(toggle);
    expect(screen.queryByText(EXPLANATION)).toBeNull();
    expect(update).toHaveBeenCalledTimes(2);
    expect(ask).toHaveBeenCalledTimes(2);
  });
});

describe("SystemEchoReferenceSwitch", () => {
  it("is off by default without a Beta badge (#1069), with the hint and no status line", async () => {
    expect(settings.systemEchoReference).toBe(false);
    const { toggle, update } = await show(null, false);
    expect(toggle).not.toBeChecked();
    expect(toggle).toBeEnabled();
    expect(screen.queryByText("Beta")).toBeNull();
    expect(screen.getByText(/Keeps music, videos and games/u)).toHaveTextContent(
      "It is never sent, recorded or stored. Not needed with headphones.",
    );
    expect(line()).toBeEmptyDOMElement();
    fireEvent.click(toggle);
    expect(update).toHaveBeenCalledWith({ systemEchoReference: true });
  });

  it("links the hint and the status line to the switch; the status is a polite live region", async () => {
    const { toggle } = await show(null, false);
    const described = (toggle.getAttribute("aria-describedby") ?? "").split(" ");
    const hint = screen.getByText(/Keeps music, videos and games/u);
    expect(described).toEqual([hint.id, line().id]);
    expect(line()).toHaveAttribute("role", "status");
    expect(line()).toHaveAttribute("aria-live", "polite");
  });

  it("says that it starts with the connection while no server is connected", async () => {
    const { toggle } = await show({ state: "active", reason: null });
    expect(toggle).toBeChecked();
    expect(toggle).toBeEnabled();
    expect(line()).toHaveTextContent("Starts when you connect");
  });

  it("offers no status line while the engine has not answered", () => {
    vi.spyOn(api, "systemEchoReferenceStatus").mockReturnValue(new Promise(() => undefined));
    render(
      <SystemEchoReferenceSwitch
        settings={{ ...settings, systemEchoReference: true }}
        update={vi.fn()}
      />,
    );
    expect(screen.getByRole("switch", { name: NAME })).toBeEnabled();
    expect(line()).toBeEmptyDOMElement();
  });

  it("logs a failed status query", async () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "systemEchoReferenceStatus").mockRejectedValue(new Error("gone"));
    render(<SystemEchoReferenceSwitch settings={settings} update={vi.fn()} />);
    await waitFor(() => {
      expect(log).toHaveBeenCalledWith(
        "Reading the system echo reference status failed",
        expect.any(Error),
      );
    });
  });

  it("turns off again on a click and never without one", async () => {
    const { toggle, update } = await show({ state: "active", reason: null });
    expect(update).not.toHaveBeenCalled();
    fireEvent.click(toggle);
    expect(update).toHaveBeenCalledExactlyOnceWith({ systemEchoReference: false });
  });

  it("reads the status again when the settings record changes", async () => {
    const query = vi.spyOn(api, "systemEchoReferenceStatus");
    const view = render(<SystemEchoReferenceSwitch settings={settings} update={vi.fn()} />);
    await waitFor(() => {
      expect(query).toHaveBeenCalledTimes(1);
    });
    await api.settingsUpdate({ ...settings, echoCancellation: false, systemEchoReference: true });
    view.rerender(
      <SystemEchoReferenceSwitch
        settings={{ ...settings, echoCancellation: false, systemEchoReference: true }}
        update={vi.fn()}
      />,
    );
    await waitFor(() => {
      expect(line()).toHaveTextContent("Needs echo cancellation.");
    });
    expect(query).toHaveBeenCalledTimes(2);
    const toggle = screen.getByRole("switch", { name: NAME });
    expect(toggle).toBeDisabled();
    expect(toggle).toBeChecked();
  });

  describe("disabled with a reason", () => {
    const cases: [SystemEchoReferenceStatus["reason"], string][] = [
      ["echo_cancellation_off", "Needs echo cancellation."],
      ["low_latency", "Not available in low-latency mode."],
      ["no_pipewire", `Needs PipeWire. ${HEADPHONES}`],
      ["os_too_old", `Needs macOS 14.2 or newer. ${HEADPHONES}`],
      ["unsupported_platform", `Not available on this system yet. ${HEADPHONES}`],
    ];
    it.each(cases)("%s", async (reason, text) => {
      const { toggle, update } = await show({ state: "unavailable", reason });
      expect(toggle).toBeDisabled();
      // The stored value stays visible and untouched.
      expect(toggle).toBeChecked();
      expect(line()).toHaveTextContent(text);
      // A real click, which a disabled control ignores (`fireEvent` would bypass that).
      act(() => {
        toggle.click();
      });
      expect(toggle).toBeChecked();
      expect(update).not.toHaveBeenCalled();
    });

    it("names FreeBSD there", async () => {
      const info = await api.appInfo();
      vi.spyOn(api, "appInfo").mockResolvedValue({ ...info, os: "FreeBSD 14.3 amd64" });
      const { toggle } = await show(
        { state: "unavailable", reason: "unsupported_platform" },
        false,
      );
      await waitFor(() => {
        expect(line()).toHaveTextContent(`Not available on FreeBSD. ${HEADPHONES}`);
      });
      expect(toggle).toBeDisabled();
      expect(toggle).not.toBeChecked();
    });
  });

  describe("connected to a server", () => {
    beforeEach(async () => {
      getServerState(); // binds the store before the snapshot arrives
      await api.connect(1, null, null);
      await waitFor(() => {
        expect(getServerState().connected).toBe(true);
      });
    });

    it("shows Active while the capture runs", async () => {
      await show({ state: "active", reason: null });
      await waitFor(() => {
        expect(line()).toHaveTextContent("Active");
      });
    });

    it("explains the fallback and the missing macOS permission", async () => {
      const { toggle } = await show({ state: "fallback", reason: null });
      await waitFor(() => {
        expect(line()).toHaveTextContent(
          "Not working right now. Only Mumcord's own sound is removed. Mumcord keeps trying.",
        );
      });
      expect(toggle).toBeEnabled();
      act(() => {
        api.mock.setSystemEchoReferenceStatus({ state: "permission_needed", reason: null });
      });
      expect(line()).toHaveTextContent("macOS has not allowed this yet.");
      expect(toggle).toBeEnabled();
    });

    it("offers System Settings while macOS has not allowed it", async () => {
      const open = vi.spyOn(api, "systemEchoReferenceOpenPermissionSettings");
      await show({ state: "fallback", reason: null });
      expect(screen.queryByRole("button", { name: "Open System Settings" })).toBeNull();
      act(() => {
        api.mock.setSystemEchoReferenceStatus({ state: "permission_needed", reason: null });
      });
      fireEvent.click(screen.getByRole("button", { name: "Open System Settings" }));
      expect(open).toHaveBeenCalledTimes(1);
    });

    it("follows the engine's event", async () => {
      await show({ state: "fallback", reason: null });
      act(() => {
        api.mock.emit("systemEchoReferenceChanged", { status: { state: "active", reason: null } });
      });
      expect(line()).toHaveTextContent("Active");
    });

    it("shows no status line while the switch is off", async () => {
      await show({ state: "off", reason: null }, false);
      expect(line()).toBeEmptyDOMElement();
    });
  });
});

describe("echoReferenceView", () => {
  const base = { enabled: true, connected: true, freebsd: false };

  it("treats an unavailable status without a reason as an unsupported system", () => {
    expect(echoReferenceView({ ...base, status: { state: "unavailable", reason: null } })).toEqual({
      disabled: true,
      line: "unsupported",
    });
  });

  it("shows nothing when the switch is on but the engine reports off", () => {
    expect(echoReferenceView({ ...base, status: { state: "off", reason: null } })).toEqual({
      disabled: false,
      line: null,
    });
  });
});

describe("the mock's status", () => {
  it("follows the settings until a status is forced, and announces the forced one", async () => {
    expect(await api.systemEchoReferenceStatus()).toEqual({ state: "off", reason: null });
    const seen: SystemEchoReferenceStatus[] = [];
    api.on("systemEchoReferenceChanged", (event) => seen.push(event.status));
    api.mock.setSystemEchoReferenceStatus({ state: "unavailable", reason: "no_pipewire" });
    expect(await api.systemEchoReferenceStatus()).toEqual({
      state: "unavailable",
      reason: "no_pipewire",
    });
    api.mock.setSystemEchoReferenceStatus(null);
    expect(seen).toEqual([
      { state: "unavailable", reason: "no_pipewire" },
      { state: "off", reason: null },
    ]);
  });
});
