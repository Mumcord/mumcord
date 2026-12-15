import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type RelayInfo } from "../../api";
import { applyLanguage } from "../../i18n";
import { RelayTrustDialog } from "./RelayTrustDialog";
import { closeRelayDetails, getRelayDetails, openRelayDetails } from "./relayTrust";

vi.mock("../servers", () => ({
  useServers: () => ({ servers: [{ id: 1, label: "Night Owls", address: "owls.example.org" }] }),
}));

const SERVER = 1;

function relay(status: RelayInfo["status"], fingerprint: string | null = "AA:BB"): RelayInfo {
  return {
    bots: ["Mumbot"],
    host: "relay.example.org",
    status,
    firstSeen: null,
    uses: [],
    broadcastMax: null,
    fingerprint,
    previousFingerprint: "CC:DD",
    registeredOnly: false,
    version: null,
  };
}

let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  closeRelayDetails();
  setApi(undefined);
  vi.restoreAllMocks();
});

async function openWaiting(info = relay({ kind: "untrusted", keptBlocked: false })) {
  vi.spyOn(api, "relayInfo").mockResolvedValue(info);
  render(<RelayTrustDialog />);
  act(() => {
    openRelayDetails(SERVER);
  });
  await screen.findByRole("dialog");
}

describe("RelayTrustDialog", () => {
  it("shows nothing while no details are open", () => {
    render(<RelayTrustDialog />);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows the old and the new fingerprint for the server", async () => {
    await openWaiting();
    expect(screen.getByRole("dialog", { name: /Night Owls/ })).toBeInTheDocument();
    expect(screen.getByText("CC:DD")).toBeInTheDocument();
    expect(screen.getByText("AA:BB")).toBeInTheDocument();
  });

  it("trusts the new relay and closes", async () => {
    const trust = vi.spyOn(api, "relayTrustNew").mockResolvedValue(undefined);
    await openWaiting();
    fireEvent.click(screen.getByRole("button", { name: "Trust new relay" }));
    await waitFor(() => {
      expect(getRelayDetails()).toBeNull();
    });
    expect(trust).toHaveBeenCalledWith(SERVER);
  });

  it("says so and stays open when trusting fails", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "relayTrustNew").mockRejectedValue(new Error("boom"));
    await openWaiting();
    fireEvent.click(screen.getByRole("button", { name: "Trust new relay" }));
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(getRelayDetails()).toBe(SERVER);
  });

  it("closes with 'Not now' without trusting", async () => {
    const trust = vi.spyOn(api, "relayTrustNew");
    await openWaiting();
    fireEvent.click(screen.getByRole("button", { name: "Not now" }));
    expect(getRelayDetails()).toBeNull();
    expect(trust).not.toHaveBeenCalled();
  });

  it("closes by itself once the relay needs no decision", async () => {
    await openWaiting();
    act(() => {
      api.mock.emit("relayChanged", { serverId: SERVER, info: relay({ kind: "available" }) });
    });
    await waitFor(() => {
      expect(getRelayDetails()).toBeNull();
    });
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
