import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi } from "../../api";
import { applyLanguage } from "../../i18n";
import { axeViolations } from "../../test/axe";
import { stubDialog } from "../channels/testUtils";
import { UpdateCheckPrompt, type UpdateCheckPromptApi } from "./UpdateCheckPrompt";
import { updateCheckPending } from "./promptsDue";

beforeAll(async () => {
  stubDialog();
  await applyLanguage("en");
});

function fakeApi(pending: boolean) {
  const api: UpdateCheckPromptApi = {
    pending: vi.fn(() => Promise.resolve(pending)),
    answer: vi.fn(() => Promise.resolve()),
  };
  return api;
}

const NAME = "Check for new versions?";

describe("UpdateCheckPrompt", () => {
  it("stays hidden when the question was answered", async () => {
    const api = fakeApi(false);
    render(<UpdateCheckPrompt api={api} />);
    await waitFor(() => {
      expect(api.pending).toHaveBeenCalled();
    });
    expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
  });

  it("stays hidden when the package manager owns the install", () => {
    // FreeBSD: `pkg upgrade` is the only update path, so the question never appears.
    const settings = { wizardCompleted: true, updateCheck: "unset" };
    expect(updateCheckPending(settings, "appImage")).toBe(true);
    expect(updateCheckPending(settings, "pkg")).toBe(false);
    expect(updateCheckPending({ ...settings, updateCheck: "no" }, "appImage")).toBe(false);
  });

  it("asks once and stores a yes", async () => {
    const api = fakeApi(true);
    render(<UpdateCheckPrompt api={api} />);
    const dialog = await screen.findByRole("dialog", { name: NAME });
    expect(await axeViolations(dialog)).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Yes" }));
    await waitFor(() => {
      expect(api.answer).toHaveBeenCalledWith(true);
    });
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
    });
  });

  it("stores a no", async () => {
    const api = fakeApi(true);
    render(<UpdateCheckPrompt api={api} />);
    await screen.findByRole("dialog", { name: NAME });
    fireEvent.click(screen.getByRole("button", { name: "No" }));
    await waitFor(() => {
      expect(api.answer).toHaveBeenCalledWith(false);
    });
  });

  it("shows an error and lets the user try again when saving the answer fails", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const api = fakeApi(true);
    vi.mocked(api.answer).mockRejectedValueOnce(new Error("disk"));
    render(<UpdateCheckPrompt api={api} />);
    await screen.findByRole("dialog", { name: NAME });
    fireEvent.click(screen.getByRole("button", { name: "Yes" }));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Yes" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Yes" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
    });
  });

  it("hides the question for this start on Escape without answering", async () => {
    const api = fakeApi(true);
    render(<UpdateCheckPrompt api={api} />);
    const dialog = await screen.findByRole("dialog", { name: NAME });
    fireEvent(dialog, new Event("cancel", { cancelable: true }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
    });
    expect(api.answer).not.toHaveBeenCalled();
  });

  it("logs and stays hidden when the question cannot be read", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const api = fakeApi(true);
    vi.mocked(api.pending).mockRejectedValue(new Error("db"));
    render(<UpdateCheckPrompt api={api} />);
    await waitFor(() => {
      expect(error).toHaveBeenCalled();
    });
    expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
  });
});

describe("UpdateCheckPrompt with the engine", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("asks existing users who finished the wizard and stores the answer in the settings", async () => {
    const mock = createMockApi();
    setApi(mock);
    const settings = await mock.settingsGet();
    await mock.settingsUpdate({ ...settings, wizardCompleted: true, updateCheck: "unset" });
    render(<UpdateCheckPrompt />);
    await screen.findByRole("dialog", { name: NAME });
    fireEvent.click(screen.getByRole("button", { name: "Yes" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
    });
    expect((await mock.settingsGet()).updateCheck).toBe("yes");
  });
});
