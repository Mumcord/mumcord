import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi } from "../../api";
import { applyLanguage } from "../../i18n";
import { axeViolations } from "../../test/axe";
import { stubDialog } from "../channels/testUtils";
import { HelpImprovePrompt, type HelpImprovePromptApi } from "./HelpImprovePrompt";
import { helpImprovePending } from "./promptsDue";
import { UpdateCheckPrompt, type UpdateCheckPromptApi } from "./UpdateCheckPrompt";

beforeAll(async () => {
  stubDialog();
  await applyLanguage("en");
});

afterEach(() => {
  setApi(undefined);
});

function fakeApi(pending: boolean) {
  const api: HelpImprovePromptApi = {
    pending: vi.fn(() => Promise.resolve(pending)),
    answer: vi.fn(() => Promise.resolve()),
  };
  return api;
}

const NAME = "Help improve Mumcord?";

async function shown(api: HelpImprovePromptApi) {
  render(<HelpImprovePrompt api={api} />);
  return screen.findByRole("dialog", { name: NAME });
}

async function closed() {
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
  });
}

describe("HelpImprovePrompt (#908)", () => {
  it("is due only after the setup, until it is answered", () => {
    expect(helpImprovePending({ wizardCompleted: true, telemetryAsked: false })).toBe(true);
    expect(helpImprovePending({ wizardCompleted: false, telemetryAsked: false })).toBe(false);
    expect(helpImprovePending({ wizardCompleted: true, telemetryAsked: true })).toBe(false);
  });

  it("stays hidden when the question was answered", async () => {
    const api = fakeApi(false);
    render(<HelpImprovePrompt api={api} />);
    await waitFor(() => {
      expect(api.pending).toHaveBeenCalled();
    });
    expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
  });

  it("Keep them off stores both off, with the switches off by default", async () => {
    const api = fakeApi(true);
    const dialog = await shown(api);
    expect(await axeViolations(dialog)).toEqual([]);
    expect(screen.getByRole("switch", { name: "Install and update reports" })).not.toBeChecked();
    expect(screen.getByRole("switch", { name: "Usage measurements" })).not.toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Keep them off" }));
    await waitFor(() => {
      expect(api.answer).toHaveBeenCalledWith({ install: false, metrics: false });
    });
    await closed();
  });

  it("Turn both on stores both on", async () => {
    const api = fakeApi(true);
    await shown(api);
    fireEvent.click(screen.getByRole("button", { name: "Turn both on" }));
    await waitFor(() => {
      expect(api.answer).toHaveBeenCalledWith({ install: true, metrics: true });
    });
    await closed();
  });

  it("stores the switches as set", async () => {
    const api = fakeApi(true);
    await shown(api);
    fireEvent.click(screen.getByRole("switch", { name: "Install and update reports" }));
    fireEvent.click(screen.getByRole("button", { name: "Save choice" }));
    await waitFor(() => {
      expect(api.answer).toHaveBeenCalledWith({ install: true, metrics: false });
    });
  });

  it("counts Escape as an answer that keeps both off", async () => {
    const api = fakeApi(true);
    const dialog = await shown(api);
    fireEvent.click(screen.getByRole("switch", { name: "Usage measurements" }));
    fireEvent(dialog, new Event("cancel", { cancelable: true }));
    await waitFor(() => {
      expect(api.answer).toHaveBeenCalledWith({ install: false, metrics: false });
    });
    await closed();
  });

  it("shows what is sent on top of the question", async () => {
    setApi(createMockApi());
    await shown(fakeApi(true));
    fireEvent.click(screen.getByRole("button", { name: "Show what's sent" }));
    expect(await screen.findByRole("dialog", { name: "What Mumcord sends" })).toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: NAME })).toBeInTheDocument();
  });

  it("stays open and says so when saving fails", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const api = fakeApi(true);
    vi.mocked(api.answer).mockRejectedValueOnce(new Error("disk full"));
    await shown(api);
    fireEvent.click(screen.getByRole("button", { name: "Keep them off" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("That did not work.");
    expect(screen.getByRole("dialog", { name: NAME })).toBeInTheDocument();
  });

  it("waits until the update check question is answered", async () => {
    const update: UpdateCheckPromptApi = {
      pending: vi.fn(() => Promise.resolve(true)),
      answer: vi.fn(() => Promise.resolve()),
    };
    const help = fakeApi(true);
    render(
      <>
        <UpdateCheckPrompt api={update} />
        <HelpImprovePrompt api={help} />
      </>,
    );
    await screen.findByRole("dialog", { name: "Check for new versions?" });
    await act(async () => {
      await Promise.resolve();
    });
    expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "No" }));
    expect(await screen.findByRole("dialog", { name: NAME })).toBeInTheDocument();
  });
});

describe("HelpImprovePrompt with the engine", () => {
  it("asks after the setup and saves the choice in the settings", async () => {
    const mock = createMockApi();
    setApi(mock);
    const settings = await mock.settingsGet();
    await mock.settingsUpdate({ ...settings, wizardCompleted: true, telemetryAsked: false });
    render(<HelpImprovePrompt />);
    await screen.findByRole("dialog", { name: NAME });
    fireEvent.click(screen.getByRole("switch", { name: "Usage measurements" }));
    fireEvent.click(screen.getByRole("button", { name: "Save choice" }));
    await closed();
    const saved = await mock.settingsGet();
    expect(saved.telemetryAsked).toBe(true);
    expect(saved.telemetryMetrics).toBe(true);
    expect(saved.telemetryInstall).toBe(false);
  });

  it("logs and stays hidden when the question cannot be read", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const api = fakeApi(true);
    vi.mocked(api.pending).mockRejectedValue(new Error("db"));
    render(<HelpImprovePrompt api={api} />);
    await waitFor(() => {
      expect(error).toHaveBeenCalled();
    });
    expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
    error.mockRestore();
  });
});
