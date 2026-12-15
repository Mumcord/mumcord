import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type CrashReport, type MockApi } from "../../api";
import { applyLanguage } from "../../i18n";
import { stubDialog } from "../channels/testUtils";
import { CrashNotice } from "./CrashNotice";
import { resetUnseenOnce } from "./crashNoticeOnce";

beforeAll(async () => {
  stubDialog();
  await applyLanguage("en");
});

const report = (over: Partial<CrashReport> = {}): CrashReport => ({
  id: "crash-1",
  created: 1_700_000_000,
  version: "0.13.0",
  kind: "panic",
  signal: null,
  cause: "index out of bounds",
  uploaded: false,
  ...over,
});

let api: MockApi;

function mount(reports: CrashReport[]) {
  api = createMockApi({ crashReports: reports });
  setApi(api);
  return render(<CrashNotice />);
}

beforeEach(() => {
  resetUnseenOnce();
});
afterEach(() => {
  vi.restoreAllMocks();
  resetUnseenOnce();
});

describe("CrashNotice", () => {
  it("shows nothing when no crash happened", async () => {
    mount([]);
    await waitFor(() => {
      expect(screen.queryByRole("alertdialog")).toBeNull();
    });
  });

  it("tells about the newest crash with its version and cause, once per run", async () => {
    mount([report(), report({ id: "crash-0", cause: "older" })]);
    const dialog = await screen.findByRole("alertdialog", { name: "Mumcord closed unexpectedly" });
    expect(dialog).toHaveTextContent("crash-1");
    expect(dialog).toHaveTextContent("v0.13.0");
    expect(dialog).toHaveTextContent("index out of bounds");
    expect(dialog).not.toHaveTextContent("older");
  });

  it("copies the report text for a bug report", async () => {
    mount([report()]);
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(null);
    await screen.findByRole("alertdialog");
    fireEvent.click(screen.getByRole("button", { name: "Copy" }));
    expect(await screen.findByText("Copied. Paste it into the bug report.")).toBeTruthy();
    expect(copy).toHaveBeenCalledWith(expect.stringContaining("index out of bounds"));
  });

  it("says so when copying fails", async () => {
    mount([report()]);
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "copyText").mockRejectedValue(new Error("no clipboard"));
    await screen.findByRole("alertdialog");
    fireEvent.click(screen.getByRole("button", { name: "Copy" }));
    expect(await screen.findByText(/That did not work/)).toBeTruthy();
  });

  it("opens the upload confirmation, sends nothing until Send, and reports success", async () => {
    mount([report()]);
    const upload = vi.spyOn(api, "crashUpload").mockResolvedValue(undefined as never);
    await screen.findByRole("alertdialog");
    fireEvent.click(screen.getByRole("button", { name: "Report crash…" }));
    await screen.findByText("Send crash report to the Mumcord team?");
    expect(upload).not.toHaveBeenCalled();
    fireEvent.change(screen.getByLabelText(/What were you doing/), {
      target: { value: "watching a share" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send report" }));
    expect(await screen.findByText("Report sent. Thank you!")).toBeTruthy();
    expect(upload).toHaveBeenCalledWith("crash-1", "watching a share");
  });

  it("goes back to the notice when the upload is cancelled", async () => {
    mount([report()]);
    await screen.findByRole("alertdialog");
    fireEvent.click(screen.getByRole("button", { name: "Report crash…" }));
    fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(await screen.findByRole("alertdialog")).toBeTruthy();
  });

  it("closes with Close", async () => {
    mount([report()]);
    await screen.findByRole("alertdialog");
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("logs and shows nothing when the reports cannot be read", async () => {
    api = createMockApi();
    vi.spyOn(api, "crashTakeUnseen").mockRejectedValue(new Error("db"));
    setApi(api);
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(<CrashNotice />);
    await waitFor(() => {
      expect(error).toHaveBeenCalled();
    });
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });
});
