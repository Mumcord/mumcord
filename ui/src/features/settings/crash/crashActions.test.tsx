import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type CrashReport, type MockApi } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { stubDialog } from "../../channels/testUtils";
import { CrashReportsCard } from "./CrashReportsCard";

const report = (id: string, extra: Partial<CrashReport> = {}): CrashReport => ({
  id,
  created: 1794001864,
  version: "0.7.1",
  kind: "signal",
  signal: "SIGSEGV",
  cause: `cause of ${id}`,
  uploaded: false,
  ...extra,
});

let api: MockApi;

async function open(reports: CrashReport[]) {
  api = createMockApi({ crashReports: reports });
  setApi(api);
  render(<CrashReportsCard />);
  await screen.findByRole("list", { name: "Saved crash reports" });
}

beforeEach(async () => {
  stubDialog();
  await applyLanguage("en");
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("crash report actions", () => {
  it("labels the kind of every report", async () => {
    await open([
      report("a"),
      report("b", { kind: "panic" }),
      report("c", { kind: "unexpected", uploaded: true }),
    ]);
    expect(screen.getByText("Native crash")).toBeTruthy();
    expect(screen.getByText("App error")).toBeTruthy();
    expect(screen.getByText("Closed unexpectedly")).toBeTruthy();
    expect(screen.getAllByText("Uploaded")).toHaveLength(1);
  });

  it("copies the report text and says so", async () => {
    await open([report("a")]);
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(null);
    fireEvent.click(screen.getByRole("button", { name: /^Copy report from/ }));
    expect(await screen.findByText("Report copied. Paste it into a bug report.")).toBeTruthy();
    expect(copy).toHaveBeenCalledWith(expect.stringContaining("cause: cause of a"));
  });

  it("shows an error when copying fails", async () => {
    await open([report("a")]);
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "copyText").mockRejectedValue(new Error("no clipboard"));
    fireEvent.click(screen.getByRole("button", { name: /^Copy report from/ }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });

  it("opens the crash folder", async () => {
    await open([]);
    const folder = vi.spyOn(api, "crashOpenFolder").mockResolvedValue(null);
    fireEvent.click(screen.getByRole("button", { name: "Open folder" }));
    await waitFor(() => {
      expect(folder).toHaveBeenCalled();
    });
  });

  it("shows the details and copies them from the dialog", async () => {
    await open([report("a")]);
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(null);
    fireEvent.click(screen.getByRole("button", { name: /^Show details of report/ }));
    const dialog = await screen.findByRole("dialog", { name: /^Crash report from/ });
    expect(within(dialog).getByLabelText<HTMLTextAreaElement>("Report text").value).toContain(
      "cause: cause of a",
    );
    fireEvent.click(within(dialog).getByRole("button", { name: "Copy for a bug report" }));
    await waitFor(() => {
      expect(copy).toHaveBeenCalled();
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog", { name: /^Crash report from/ })).toBeNull();
  });

  it("reports an error when the details cannot be read", async () => {
    await open([report("a")]);
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "crashRead").mockRejectedValue(new Error("gone"));
    fireEvent.click(screen.getByRole("button", { name: /^Show details of report/ }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("hands the details over to deletion and to the upload", async () => {
    await open([report("a")]);
    fireEvent.click(screen.getByRole("button", { name: /^Show details of report/ }));
    let dialog = await screen.findByRole("dialog", { name: /^Crash report from/ });
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
    expect(await screen.findByRole("alertdialog", { name: "Delete crash report?" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

    fireEvent.click(screen.getByRole("button", { name: /^Show details of report/ }));
    dialog = await screen.findByRole("dialog", { name: /^Crash report from/ });
    fireEvent.click(within(dialog).getByRole("button", { name: "Report crash…" }));
    expect(
      await screen.findByRole("dialog", { name: "Send crash report to the Mumcord team?" }),
    ).toBeTruthy();
  });

  it("exports one report to the path that was asked for", async () => {
    await open([report("a")]);
    vi.spyOn(window, "prompt").mockReturnValue("/tmp/one.zip");
    const exportTo = vi.spyOn(api, "crashExport").mockResolvedValue(null);
    fireEvent.click(screen.getByRole("button", { name: /^Show details of report/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Export…" }));
    expect(await screen.findByText("Saved to /tmp/one.zip")).toBeTruthy();
    expect(exportTo).toHaveBeenCalledWith(["a"], "/tmp/one.zip");
  });

  it("exports all reports, and does nothing when the save dialog is cancelled", async () => {
    await open([report("a"), report("b")]);
    const prompt = vi.spyOn(window, "prompt").mockReturnValue(null);
    const exportTo = vi.spyOn(api, "crashExport").mockResolvedValue(null);
    fireEvent.click(screen.getByRole("button", { name: "Export all…" }));
    await waitFor(() => {
      expect(prompt).toHaveBeenCalled();
    });
    expect(exportTo).not.toHaveBeenCalled();

    prompt.mockReturnValue("/tmp/all.zip");
    fireEvent.click(screen.getByRole("button", { name: "Export all…" }));
    await waitFor(() => {
      expect(exportTo).toHaveBeenCalledWith([], "/tmp/all.zip");
    });
  });

  it("reports a failed export", async () => {
    await open([report("a")]);
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(window, "prompt").mockReturnValue("/tmp/all.zip");
    vi.spyOn(api, "crashExport").mockRejectedValue(new Error("disk full"));
    fireEvent.click(screen.getByRole("button", { name: "Export all…" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });

  it("deletes all reports after the confirmation and states how many go", async () => {
    await open([report("a"), report("b")]);
    fireEvent.click(screen.getByRole("button", { name: "Delete all" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Delete all crash reports?" });
    expect(within(dialog).getByText("2 reports will be removed from this computer.")).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete all" }));
    expect(await screen.findByText("All crash reports deleted.")).toBeTruthy();
    expect(await screen.findByText("No crash reports")).toBeTruthy();
  });

  it("keeps the reports when the confirmation is cancelled", async () => {
    await open([report("a")]);
    fireEvent.click(screen.getByRole("button", { name: /^Delete report from/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.getByText("cause of a")).toBeTruthy();
  });

  it("closes a dialog with Escape", async () => {
    await open([report("a")]);
    fireEvent.click(screen.getByRole("button", { name: /^Delete report from/ }));
    const dialog = await screen.findByRole("alertdialog");
    act(() => {
      dialog.dispatchEvent(new Event("cancel", { cancelable: true }));
    });
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("reports a failed deletion", async () => {
    await open([report("a")]);
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "crashDelete").mockRejectedValue(new Error("locked"));
    fireEvent.click(screen.getByRole("button", { name: /^Delete report from/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Delete" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });

  it("shows an empty list when listing the reports fails", async () => {
    api = createMockApi();
    vi.spyOn(api, "crashList").mockRejectedValue(new Error("no folder"));
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    setApi(api);
    render(<CrashReportsCard />);
    expect(await screen.findByText("No crash reports")).toBeTruthy();
  });

  it("shows an error in the upload dialog when sending fails, and lets the user cancel", async () => {
    await open([report("a")]);
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "crashUpload").mockRejectedValue(new Error("offline"));
    fireEvent.click(screen.getByRole("button", { name: /^Report the crash from/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Send report" }));
    expect(await screen.findByText(/report could not be sent/)).toBeTruthy();
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Send report" }).disabled).toBe(
      false,
    );
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
