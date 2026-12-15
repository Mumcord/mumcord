import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { getServerState } from "../channels/serverStore";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import type { MockApi } from "../../api";
import { closeServerAdmin, currentBanWindow, resetServerAdmin } from "../admin/banStore";
import { ServerInfoPanel } from "./ServerInfoPanel";

let api: MockApi;

/** Sets the root channel's permissions; the mock reports them as the server's own answer. */
function grant(patch: {
  write?: boolean;
  ban?: boolean;
  register?: boolean;
  kick?: boolean;
  muteDeafen?: boolean;
}): void {
  const root = getServerState().channels.get(0);
  if (!root) throw new Error("root channel missing");
  act(() => {
    api.mock.updateChannel(0, { ...root, permissions: { ...root.permissions, ...patch } });
  });
}

function renderPanel(): void {
  render(<ServerInfoPanel serverState={getServerState()} onClose={() => undefined} />);
}

beforeEach(async () => {
  api = await connectedMock({ bindStore: true });
  stubDialog();
});

afterEach(() => {
  closeServerAdmin();
  resetServerAdmin();
  vi.restoreAllMocks();
  resetAll();
});

describe("server info admin section", () => {
  it("shows no Admin section for a user without admin rights (FR-10.3, AC-10.1)", async () => {
    renderPanel();
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).queryByText("Your rights here")).toBeNull();
    expect(within(dialog).queryByText("Server notice")).toBeNull();
  });

  it("shows rights, limits, the welcome hint, the notice and the administration link (FR-10.54, AC-10.39)", async () => {
    grant({ write: true, ban: true, register: true, kick: true, muteDeafen: true });
    renderPanel();
    const dialog = await screen.findByRole("dialog");
    const section = within(dialog).getByText("Your rights here").closest("section");
    if (!section) throw new Error("admin section not found");
    expect(within(section).getByText("Server limits")).toBeTruthy();
    expect(within(section).getByText("Welcome text")).toBeTruthy();
    expect(within(section).getByText("Server notice")).toBeTruthy();
    expect(within(section).getByText("Ban list & registered users")).toBeTruthy();
    expect(within(section).getByText("Edit")).toBeTruthy();
    // Rights at the root in their plain names, joined on one line (Q3.11).
    expect(within(section).getByText(/Mute others · Edit permissions · Kick/)).toBeTruthy();
  });

  it("hides the notice Edit without Write and the administration link without Ban or Register (FR-10.54)", async () => {
    grant({ kick: true });
    renderPanel();
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).queryByText("Edit")).toBeNull();
    expect(within(dialog).queryByText("Ban list & registered users")).toBeNull();
  });
});

describe("server facts and copy buttons (FR-1.10)", () => {
  it("shows the server, the session and the certificate", async () => {
    renderPanel();
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/Mumble .+ on Linux$/)).toBeTruthy();
    expect(within(dialog).getByText("Trusted, unchanged")).toBeTruthy();
    expect(within(dialog).getByText("CN=Example Root CA, O=Example Org")).toBeTruthy();
    expect(within(dialog).getByText("2026-03-01 to 2027-03-01")).toBeTruthy();
    expect(within(dialog).getByText(/^Yes, as /)).toBeTruthy();
  });

  it("warns when the certificate is not trusted and shows an unlimited user count plainly", async () => {
    const state = getServerState();
    if (!state.info) throw new Error("no server info");
    render(
      <ServerInfoPanel
        serverState={{
          ...state,
          info: { ...state.info, tlsTrusted: false, maxUsers: null, registered: false },
        }}
        onClose={() => undefined}
      />,
    );
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Not trusted")).toBeTruthy();
    expect(within(dialog).getByText("No")).toBeTruthy();
  });

  it("shows and hides the PEM certificate", async () => {
    renderPanel();
    const dialog = await screen.findByRole("dialog");
    const toggle = within(dialog).getByRole("button", { name: "Show certificate" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(within(dialog).getByText(/BEGIN CERTIFICATE/)).toBeTruthy();
    fireEvent.click(toggle);
    expect(within(dialog).queryByText(/BEGIN CERTIFICATE/)).toBeNull();
  });

  it("copies the fingerprint and confirms it", async () => {
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(null);
    renderPanel();
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Copy fingerprint" }));
    expect(copy).toHaveBeenCalledWith(expect.stringMatching(/^9F:2C:41:7A/));
    expect(await within(dialog).findByRole("button", { name: "Copied" })).toBeTruthy();
  });

  it("copies the address once the connection card is ready", async () => {
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(null);
    renderPanel();
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(await within(dialog).findByRole("button", { name: "Copy address" }));
    expect(copy).toHaveBeenCalledOnce();
    expect(copy.mock.calls[0]?.[0]).toMatch(/:\d+$/);
  });

  it("copies a diagnostics report without the welcome text's markup being dropped", async () => {
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(null);
    renderPanel();
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("Transport");
    fireEvent.click(within(dialog).getByRole("button", { name: "Copy diagnostics" }));
    const report = copy.mock.calls[0]?.[0] ?? "";
    expect(report).toContain("Version: ");
    expect(report).toContain("Session ID: ");
    expect(report).toContain("Transport: ");
    expect(report).toContain("Welcome text: Welcome to the <b>mock</b> server.");
    expect(await within(dialog).findByRole("button", { name: "Copied" })).toBeTruthy();
  });

  it("stays quiet when the clipboard refuses", async () => {
    vi.spyOn(api, "copyText").mockRejectedValue(new Error("denied"));
    renderPanel();
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Copy fingerprint" }));
    expect(within(dialog).getByRole("button", { name: "Copy fingerprint" })).toBeTruthy();
  });

  it("closes from the header button and the footer button", async () => {
    const onClose = vi.fn();
    render(<ServerInfoPanel serverState={getServerState()} onClose={onClose} />);
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getAllByRole("button", { name: "Close" })[0] as HTMLElement);
    fireEvent.click(within(dialog).getAllByRole("button", { name: "Close" })[1] as HTMLElement);
    expect(onClose).toHaveBeenCalledTimes(2);
  });
});

describe("the admin section's actions (FR-10.29, FR-10.54)", () => {
  it("opens the notice editor from Edit and closes it again", async () => {
    grant({ write: true });
    renderPanel();
    fireEvent.click(await screen.findByRole("button", { name: "Edit\u2026" }));
    const editor = await screen.findByRole("dialog", { name: "Edit server notice" });
    fireEvent.click(within(editor).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog", { name: "Edit server notice" })).toBeNull();
  });

  it("opens the administration window from the link", async () => {
    grant({ ban: true });
    renderPanel();
    fireEvent.click(await screen.findByText("Ban list & registered users\u2026"));
    expect(currentBanWindow()?.serverId).toBe(1);
  });

  it("asks the server for a notice it has not sent yet", async () => {
    const root = getServerState().channels.get(0);
    if (!root) throw new Error("root channel missing");
    const request = vi.spyOn(api, "channelDescriptionRequest");
    act(() => {
      api.mock.updateChannel(0, { ...root, hasDescription: true, description: null });
    });
    renderPanel();
    await screen.findByRole("dialog");
    expect(request).toHaveBeenCalledWith(1, 0);
  });

  it("logs a failed notice fetch instead of breaking the panel", async () => {
    const root = getServerState().channels.get(0);
    if (!root) throw new Error("root channel missing");
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "channelDescriptionRequest").mockRejectedValue(new Error("offline"));
    act(() => {
      api.mock.updateChannel(0, { ...root, hasDescription: true, description: null });
    });
    renderPanel();
    await screen.findByRole("dialog");
    await vi.waitFor(() => {
      expect(log).toHaveBeenCalledWith("Fetching the server notice failed", expect.any(Error));
    });
  });
});
