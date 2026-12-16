import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CompanionUpdate, MockApi } from "../../../api";
import { connectedMock, resetAll } from "../../channels/testUtils";
import { CompanionNotices } from "./CompanionNotices";

const outdated: CompanionUpdate = {
  companion: "mumbot",
  state: "outdated",
  running: "0.4.1",
  latest: "0.6.1",
  security: false,
  releaseUrl: "https://github.com/Mumcord/mumbot/releases/tag/v0.6.1",
  hint: false,
  notice: true,
};

let api: MockApi;

beforeEach(async () => {
  api = await connectedMock({ bindStore: true });
});

afterEach(() => {
  vi.restoreAllMocks();
  resetAll();
});

describe("CompanionNotices", () => {
  it("shows nothing while no companion of a connected server is outdated", async () => {
    const { container } = render(<CompanionNotices />);
    await act(async () => {});
    expect(container.querySelector(".cmp-notices")?.children).toHaveLength(0);
  });

  it("shows a notice when the backend reports an outdated companion, and dismisses it", async () => {
    const dismiss = vi.spyOn(api, "companionUpdatesDismiss");
    render(<CompanionNotices />);
    act(() => {
      api.mock.emit("companionUpdatesChanged", { serverId: 1, companions: [outdated] });
    });
    expect(await screen.findByText("Mumbot 0.4.1 is running. 0.6.1 is available.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(dismiss).toHaveBeenCalledWith(1);
    await waitFor(() => {
      expect(screen.queryByText("Mumbot 0.4.1 is running. 0.6.1 is available.")).toBeNull();
    });
  });

  it("logs when dismissing fails and keeps the notice", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "companionUpdatesDismiss").mockRejectedValue(new Error("no"));
    render(<CompanionNotices />);
    act(() => {
      api.mock.emit("companionUpdatesChanged", { serverId: 1, companions: [outdated] });
    });
    fireEvent.click(await screen.findByRole("button", { name: "Dismiss" }));
    await waitFor(() => {
      expect(error).toHaveBeenCalled();
    });
    expect(screen.getByText("Mumbot 0.4.1 is running. 0.6.1 is available.")).toBeTruthy();
  });

  it("ignores an update that the user dismissed before", async () => {
    render(<CompanionNotices />);
    act(() => {
      api.mock.emit("companionUpdatesChanged", {
        serverId: 1,
        companions: [{ ...outdated, notice: false }],
      });
    });
    await act(async () => {});
    expect(screen.queryByRole("button", { name: "Dismiss" })).toBeNull();
  });
});
