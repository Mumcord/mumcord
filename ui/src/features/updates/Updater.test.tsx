import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type UpdateStatus } from "../../api";
import { applyLanguage } from "../../i18n";
import { stubDialog } from "../channels/testUtils";
import { Updater } from "./Updater";

let api: MockApi;

beforeAll(async () => {
  stubDialog();
  await applyLanguage("en");
});

beforeEach(() => {
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  setApi(undefined);
});

async function emit(change: Partial<UpdateStatus>, prompt: boolean) {
  const status = { ...(await api.updateStatus()), ...change };
  act(() => {
    api.mock.emit("updateStatusChanged", { status, prompt });
  });
}

const offer = {
  version: "0.4.5",
  url: "https://example.com",
  notes: [],
  channel: "stable" as const,
};

describe("Updater", () => {
  it("opens the dialog when the engine asks for it", async () => {
    render(<Updater />);
    await emit({ phase: "available", offer }, false);
    expect(screen.queryByRole("dialog")).toBeNull();
    await emit({ phase: "available", offer }, true);
    expect(screen.getByRole("dialog", { name: "Update available" })).toBeInTheDocument();
  });

  it("shows the toast once the ready dialog is closed, until Later", async () => {
    render(<Updater />);
    await emit({ phase: "ready", offer }, true);
    fireEvent.click(screen.getByRole("button", { name: "Later" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByRole("region", { name: "Mumcord 0.4.5 is ready" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Later" }));
    expect(screen.queryByRole("region", { name: "Mumcord 0.4.5 is ready" })).toBeNull();
  });

  it("downloads through the engine from the dialog", async () => {
    const download = vi.spyOn(api, "updateDownload");
    render(<Updater />);
    await emit({ phase: "available", offer }, true);
    fireEvent.click(screen.getByRole("button", { name: "Download and install" }));
    expect(download).toHaveBeenCalledOnce();
  });

  it("remembers a skipped version in the settings", async () => {
    render(<Updater />);
    await emit({ phase: "available", offer }, true);
    fireEvent.click(screen.getByRole("button", { name: "Skip this version" }));
    await waitFor(async () => {
      expect((await api.settingsGet()).updateSkipped).toBe("0.4.5");
    });
  });

  it("restarts from the toast", async () => {
    const restart = vi.spyOn(api, "updateRestart");
    render(<Updater />);
    await emit({ phase: "ready", offer }, true);
    fireEvent.click(screen.getByRole("button", { name: "Later" }));
    fireEvent.click(screen.getByRole("button", { name: "Restart" }));
    expect(restart).toHaveBeenCalledOnce();
  });

  it("logs and keeps the toast when the restart fails", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "updateRestart").mockRejectedValue(new Error("busy"));
    render(<Updater />);
    await emit({ phase: "ready", offer }, true);
    fireEvent.click(screen.getByRole("button", { name: "Later" }));
    fireEvent.click(screen.getByRole("button", { name: "Restart" }));
    await waitFor(() => {
      expect(error).toHaveBeenCalled();
    });
    expect(screen.getByRole("region", { name: "Mumcord 0.4.5 is ready" })).toBeInTheDocument();
    error.mockRestore();
  });
});
