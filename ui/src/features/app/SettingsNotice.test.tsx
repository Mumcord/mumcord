import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { applyLanguage } from "../../i18n";
import { stubDialog } from "../channels/testUtils";
import { SettingsNotice, type SettingsNoticeApi } from "./SettingsNotice";

beforeAll(async () => {
  stubDialog();
  await applyLanguage("en");
});

afterEach(() => {
  vi.restoreAllMocks();
});

function fakeApi(pending: boolean): SettingsNoticeApi {
  return {
    pending: vi.fn(() => Promise.resolve(pending)),
    dismiss: vi.fn(() => Promise.resolve()),
  };
}

const NAME = "Choose your audio devices again";

describe("SettingsNotice", () => {
  it("announces nothing without an engine behind it", async () => {
    render(<SettingsNotice texts="audioDevice" onOpenSettings={vi.fn()} />);
    await Promise.resolve();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("is marked as shown and closes on Escape, without opening the settings", async () => {
    const api = fakeApi(true);
    const open = vi.fn();
    render(<SettingsNotice api={api} texts="audioDevice" onOpenSettings={open} />);
    const dialog = await screen.findByRole("dialog", { name: NAME });
    fireEvent(dialog, new Event("cancel", { cancelable: true }));
    expect(api.dismiss).toHaveBeenCalledOnce();
    expect(open).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
  });

  it("gives the focus back to what had it before", async () => {
    const api = fakeApi(true);
    render(
      <>
        <button>Opener</button>
        <SettingsNotice api={api} texts="audioDevice" onOpenSettings={vi.fn()} />
      </>,
    );
    screen.getByRole("button", { name: "Opener" }).focus();
    fireEvent.click(await screen.findByRole("button", { name: "Got it" }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Opener" })).toHaveFocus();
    });
  });

  it("logs when the notice cannot be read or saved, and still closes", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const failing = fakeApi(true);
    vi.mocked(failing.pending).mockRejectedValue(new Error("read"));
    const { unmount } = render(
      <SettingsNotice api={failing} texts="audioDevice" onOpenSettings={vi.fn()} />,
    );
    await waitFor(() => {
      expect(error).toHaveBeenCalledTimes(1);
    });
    unmount();

    const api = fakeApi(true);
    vi.mocked(api.dismiss).mockRejectedValue(new Error("write"));
    render(<SettingsNotice api={api} texts="audioDevice" onOpenSettings={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: "Got it" }));
    await waitFor(() => {
      expect(error).toHaveBeenCalledTimes(2);
    });
    expect(screen.queryByRole("dialog", { name: NAME })).toBeNull();
  });
});
