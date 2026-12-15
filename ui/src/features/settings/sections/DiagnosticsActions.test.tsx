import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vitest";
import { createMockApi, setApi, type MockApi, type Settings } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { DiagnosticsCard } from "./DiagnosticsSection";

let api: MockApi;
let settings: Settings;
let update: Mock<(change: Partial<Settings>) => void>;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
  settings = await api.settingsGet();
  update = vi.fn();
  vi.spyOn(console, "error").mockImplementation(() => undefined);
  vi.spyOn(HTMLMediaElement.prototype, "canPlayType").mockReturnValue("");
  render(<DiagnosticsCard settings={settings} update={update} />);
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("DiagnosticsCard actions", () => {
  it("saves the diagnostic file and confirms", async () => {
    const save = vi.spyOn(api, "diagnosticsSave").mockResolvedValue(true);
    fireEvent.click(screen.getByRole("button", { name: "Save diagnostic file…" }));
    expect(await screen.findByText("Diagnostic file saved.")).toBeTruthy();
    expect(save).toHaveBeenCalledWith(
      expect.objectContaining({ defaultName: "mumcord-diagnostics.txt", extensions: ["txt"] }),
    );
  });

  it("says nothing when the save dialog is cancelled", async () => {
    const save = vi.spyOn(api, "diagnosticsSave").mockResolvedValue(false);
    fireEvent.click(screen.getByRole("button", { name: "Save diagnostic file…" }));
    await vi.waitFor(() => {
      expect(save).toHaveBeenCalled();
    });
    expect(screen.queryByText("Diagnostic file saved.")).toBeNull();
  });

  it("explains a failed save in plain words", async () => {
    vi.spyOn(api, "diagnosticsSave").mockRejectedValue(new Error("disk"));
    fireEvent.click(screen.getByRole("button", { name: "Save diagnostic file…" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });

  it("copies the last lines or the whole log", async () => {
    const logText = vi.spyOn(api, "logText").mockResolvedValue("log lines");
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(null);
    fireEvent.click(screen.getByRole("button", { name: "Copy last 200 lines" }));
    expect(await screen.findByText("Log copied.")).toBeTruthy();
    expect(logText).toHaveBeenLastCalledWith(false);
    expect(copy).toHaveBeenCalledWith("log lines");
    fireEvent.click(screen.getByRole("button", { name: "Copy whole log" }));
    await vi.waitFor(() => {
      expect(logText).toHaveBeenLastCalledWith(true);
    });
  });

  it("explains a failed copy", async () => {
    vi.spyOn(api, "logText").mockRejectedValue(new Error("no log"));
    fireEvent.click(screen.getByRole("button", { name: "Copy whole log" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });

  it("opens the log folder and reports a failure", async () => {
    const open = vi.spyOn(api, "logOpenFolder").mockResolvedValue(null);
    fireEvent.click(screen.getByRole("button", { name: "Open log folder" }));
    await vi.waitFor(() => {
      expect(open).toHaveBeenCalled();
    });
    open.mockRejectedValue(new Error("no file manager"));
    fireEvent.click(screen.getByRole("button", { name: "Open log folder" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });

  it("changes the log destination and detail", () => {
    fireEvent.click(screen.getByRole("switch", { name: /Write logs to disk/ }));
    expect(update).toHaveBeenCalledWith({ logToDisk: !settings.logToDisk });
  });
});
