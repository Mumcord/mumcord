import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { MockApi } from "../../api";
import { applyLanguage } from "../../i18n";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import { resetScreenShareStore } from "../screenshare";
import { ScreenShareButton } from "./ScreenShareButton";

let api: MockApi;

beforeAll(async () => {
  stubDialog();
  await applyLanguage("en");
});

beforeEach(async () => {
  api = await connectedMock({ bindStore: true });
});

afterEach(() => {
  vi.restoreAllMocks();
  resetScreenShareStore();
  resetAll();
});

const inVoice = () => {
  api.mock.emit("voiceServerChanged", { serverId: 1 });
  const info = api.appInfo.bind(api);
  vi.spyOn(api, "appInfo").mockImplementation(async () => ({
    ...(await info()),
    os: "linux x86_64",
  }));
};
const button = () => screen.getByRole("button", { name: /sharing|Share screen/ });
const ready = async () => {
  await waitFor(() => {
    expect(button()).not.toHaveAttribute("aria-disabled");
  });
  return button();
};

describe("voice bar screen share button", () => {
  it("is blocked outside voice, stays focusable and names the reason", async () => {
    render(<ScreenShareButton />);
    const shareButton = screen.getByRole("button", { name: "Share screen" });
    expect(shareButton).toHaveAttribute("aria-disabled", "true");
    expect(shareButton).not.toBeDisabled();
    expect(shareButton).toHaveAttribute("aria-pressed", "false");
    await waitFor(() => {
      expect(shareButton).toHaveAccessibleDescription("Join a voice channel to share your screen.");
    });
    expect(shareButton).toHaveAttribute(
      "data-tooltip",
      "Join a voice channel to share your screen.",
    );
    const start = vi.spyOn(api, "screenShareStart");
    fireEvent.click(shareButton);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(start).not.toHaveBeenCalled();
  });

  it("opens the start dialog, shares, and stops again", async () => {
    inVoice();
    render(<ScreenShareButton />);
    fireEvent.click(await ready());
    fireEvent.click(
      await screen.findByRole("button", { name: "Choose what to share" }, { timeout: 5000 }),
    );
    const stop = await screen.findByRole("button", { name: "Stop sharing" });
    expect(stop).toHaveAttribute("aria-pressed", "true");
    expect(stop).toHaveAttribute("data-tooltip", "Stop sharing");
    fireEvent.click(stop);
    expect(await screen.findByRole("button", { name: "Share screen" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
  });

  it("starts nothing when the start dialog is cancelled", async () => {
    inVoice();
    const start = vi.spyOn(api, "screenShareStart");
    render(<ScreenShareButton />);
    fireEvent.click(await ready());
    fireEvent.click(await screen.findByRole("button", { name: "Cancel" }, { timeout: 5000 }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(start).not.toHaveBeenCalled();
  });

  it("reports a failed start", async () => {
    inVoice();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    api.mock.failNext("screenShareStart", "internal", "capture failed");
    render(<ScreenShareButton />);
    fireEvent.click(await ready());
    fireEvent.click(
      await screen.findByRole("button", { name: "Choose what to share" }, { timeout: 5000 }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent("Screen sharing could not start.");
  });
});
