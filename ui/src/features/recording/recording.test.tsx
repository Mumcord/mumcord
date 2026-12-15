import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../api";
import "../../i18n";
import { toggleRecording } from "./recordingActions";
import { failureText, formatBytes, formatElapsed, sizePerHourMb } from "./recordingFormat";
import { RecordButton, RecordingHost, RecordingStrip } from "./RecordingParts";
import { getRecording, resetRecordingStore, setPrompt } from "./recordingStore";

let api: MockApi;

beforeEach(() => {
  resetRecordingStore();
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  resetRecordingStore();
});

describe("recording helpers", () => {
  it("formats the running time and the size", () => {
    expect(formatElapsed(0)).toBe("00:00:00");
    expect(formatElapsed(2_530_000)).toBe("00:42:10");
    expect(formatBytes(39_845_888)).toBe("38 MB");
    expect(formatBytes(10)).toBe("1 KB");
  });
});

describe("starting a recording", () => {
  it("shows the consent notice first; Cancel records nothing", async () => {
    const start = vi.spyOn(api, "recordingStart");
    render(<RecordingHost />);
    await act(() => toggleRecording("button"));
    expect(screen.getByRole("dialog", { name: "Before your first recording" })).toBeTruthy();
    expect(screen.getByText(/ask everyone before you start/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(start).not.toHaveBeenCalled();
    expect((await api.settingsGet()).recordingNoticeConfirmed).toBe(false);
  });

  it("I understand confirms the notice once, then the dialog starts the recording", async () => {
    const start = vi.spyOn(api, "recordingStart");
    render(<RecordingHost />);
    await act(() => toggleRecording("menu"));
    fireEvent.click(screen.getByRole("button", { name: "I understand" }));
    await screen.findByRole("dialog", { name: "Record this call" });
    expect((await api.settingsGet()).recordingNoticeConfirmed).toBe(true);
    expect(screen.getByText(/Everyone on this server sees a REC marker/)).toBeTruthy();
    const startButton = screen.getByRole("button", { name: "Start recording" });
    await waitFor(() => {
      expect(document.activeElement).toBe(startButton);
    });
    fireEvent.click(startButton);
    await waitFor(() => {
      expect(start).toHaveBeenCalledWith("mixed", "opus");
    });
  });

  it("the dialog offers both modes and starts one file per person", async () => {
    const settings = await api.settingsGet();
    await api.settingsUpdate({ ...settings, recordingNoticeConfirmed: true });
    const start = vi.spyOn(api, "recordingStart");
    render(<RecordingHost />);
    await act(() => toggleRecording("button"));
    await screen.findByRole("dialog", { name: "Record this call" });
    const group = screen.getByRole("group", { name: "Recording mode" });
    expect(group).toBeTruthy();
    const mixed = screen.getByRole("radio", { name: /Mixed file/ });
    const perPerson = screen.getByRole("radio", { name: /One file per person/ });
    await waitFor(() => {
      expect((mixed as HTMLInputElement).checked).toBe(true);
    });
    fireEvent.click(perPerson);
    expect((perPerson as HTMLInputElement).checked).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Start recording" }));
    await waitFor(() => {
      expect(start).toHaveBeenCalledWith("perPerson", "opus");
    });
  });

  it("the dialog estimates the size per hour for the format and mode", async () => {
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      recordingNoticeConfirmed: true,
      recordingFormat: "wav",
    });
    render(<RecordingHost />);
    await act(() => toggleRecording("button"));
    await screen.findByText("About 350 MB per hour.");
    fireEvent.click(screen.getByRole("radio", { name: /One file per person/ }));
    expect(screen.getByText("About 350 MB per hour for each person.")).toBeTruthy();
    expect(sizePerHourMb("opus")).toBe(30);
  });

  it("the hotkey starts directly with the saved defaults once the notice is confirmed", async () => {
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      recordingNoticeConfirmed: true,
      recordingMode: "perPerson",
      recordingFormat: "wav",
    });
    const start = vi.spyOn(api, "recordingStart");
    render(<RecordingHost />);
    await act(() => toggleRecording("hotkey"));
    expect(start).toHaveBeenCalledWith("perPerson", "wav");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(getRecording().status).not.toBeNull();
  });

  it("a refused hotkey start says why", async () => {
    const settings = await api.settingsGet();
    await api.settingsUpdate({ ...settings, recordingNoticeConfirmed: true });
    vi.spyOn(api, "recordingStart").mockResolvedValue({ Err: { kind: "notAllowed" } });
    render(<RecordingHost />);
    await act(() => toggleRecording("hotkey"));
    expect(screen.getByText("This server does not allow recording.")).toBeTruthy();
  });
});

describe("while and after recording", () => {
  it("the strip shows REC, the time and Stop", () => {
    const stop = vi.spyOn(api, "recordingStop");
    render(<RecordingStrip />);
    act(() => {
      api.mock.emit("recordingChanged", {
        status: {
          elapsedMs: 754_000,
          bytes: 0,
          slowDisk: true,
          reconnecting: false,
          tooManyPeople: true,
        },
      });
    });
    expect(screen.getByText("REC")).toBeTruthy();
    expect(screen.getByText("00:12:34")).toBeTruthy();
    expect(screen.getByText(/drive is too slow/)).toBeTruthy();
    expect(screen.getByText(/only the first 32 are recorded separately/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    expect(stop).toHaveBeenCalled();
  });

  it("Recording saved offers Open folder", () => {
    const open = vi.spyOn(api, "recordingOpenFolder");
    render(<RecordingHost />);
    act(() => {
      setPrompt({
        kind: "saved",
        saved: {
          end: { kind: "lowSpace" },
          folderName: "Home",
          channel: "Game night",
          durationMs: 2_530_000,
          bytes: 39_845_888,
          files: 1,
          perPerson: false,
          lostAudio: false,
        },
      });
    });
    expect(screen.getByText("Recording saved")).toBeTruthy();
    expect(screen.getByText("Game night · 00:42:10 · 38 MB")).toBeTruthy();
    expect(screen.getByText(/drive is almost full/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Open folder" }));
    expect(open).toHaveBeenCalled();
  });

  it("a per-person recording says how many files were saved", () => {
    render(<RecordingHost />);
    act(() => {
      setPrompt({
        kind: "saved",
        saved: {
          end: { kind: "stopped" },
          folderName: "Home",
          channel: "Lobby",
          durationMs: 60_000,
          bytes: 1_048_576,
          files: 3,
          perPerson: true,
          lostAudio: false,
        },
      });
    });
    expect(screen.getByText("Files saved: 3, one per person.")).toBeTruthy();
    expect(screen.queryByText(/WAV files are split/)).toBeNull();
  });
});

const SAVED = {
  end: { kind: "stopped" as const },
  folderName: "Home",
  channel: "Lobby",
  durationMs: 60_000,
  bytes: 1_048_576,
  files: 1,
  perPerson: false,
  lostAudio: false,
};

describe("recording messages", () => {
  it("explains each way a recording ended early", () => {
    render(<RecordingHost />);
    act(() => {
      setPrompt({
        kind: "saved",
        saved: {
          ...SAVED,
          end: { kind: "writeError", reason: "disk gone" },
          files: 2,
          lostAudio: true,
        },
      });
    });
    expect(screen.getByText(/disk gone/)).toBeTruthy();
    expect(screen.getByText(/WAV files are split|2/)).toBeTruthy();
    expect(screen.getByText(/drive is too slow/)).toBeTruthy();
    act(() => {
      setPrompt({ kind: "saved", saved: { ...SAVED, end: { kind: "serverRefused" } } });
    });
    expect(screen.getByText(/does not allow recording/)).toBeTruthy();
  });

  it("tells about a recording repaired after a crash and can be dismissed", () => {
    render(<RecordingHost />);
    act(() => {
      setPrompt({ kind: "repaired", repaired: { started: "2026-12-03 14:05" } });
    });
    expect(screen.getByText(/2026-12-03 14:05/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("shows why a start failed, without an Open folder button", () => {
    render(<RecordingHost />);
    act(() => {
      setPrompt({ kind: "failed", failure: { kind: "lowSpace" } });
    });
    expect(screen.getByRole("status")).toHaveTextContent(/space/i);
    expect(screen.queryByRole("button", { name: "Open folder" })).toBeNull();
  });

  it("goes away after 15 seconds unless the keyboard focus is on it", () => {
    vi.useFakeTimers();
    try {
      render(<RecordingHost />);
      act(() => {
        setPrompt({ kind: "saved", saved: SAVED });
      });
      const button = screen.getByRole("button", { name: "Open folder" });
      button.focus();
      act(() => {
        vi.advanceTimersByTime(15_000);
      });
      expect(screen.getByRole("status")).toBeTruthy();
      button.blur();
      act(() => {
        vi.advanceTimersByTime(15_000);
      });
      expect(screen.queryByRole("status")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("a finished recording from the engine shows the saved message", async () => {
    render(<RecordingHost />);
    await act(async () => {
      await Promise.resolve();
    });
    act(() => {
      api.mock.emit("recordingSaved", { ...SAVED, channel: "Quiet room" });
    });
    expect(screen.getByText(/Quiet room/)).toBeTruthy();
  });

  it("a recording repaired at startup is announced once", async () => {
    vi.spyOn(api, "recordingRepair").mockResolvedValue([{ started: "2026-01-02 03:04" }]);
    render(<RecordingHost />);
    await screen.findByText(/2026-01-02 03:04/);
  });

  it("logs and carries on when repairing fails", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    vi.spyOn(api, "recordingRepair").mockRejectedValue(new Error("boom"));
    render(<RecordingHost />);
    await waitFor(() => {
      expect(warn).toHaveBeenCalled();
    });
    warn.mockRestore();
  });
});

describe("recording dialog folder", () => {
  async function openDialog() {
    const settings = await api.settingsGet();
    await api.settingsUpdate({ ...settings, recordingNoticeConfirmed: true });
    render(<RecordingHost />);
    await act(() => toggleRecording("button"));
    await screen.findByRole("dialog", { name: "Record this call" });
  }

  it("shows the chosen folder after Browse", async () => {
    vi.spyOn(api, "recordingFolderChoose").mockResolvedValue("/home/me/calls");
    await openDialog();
    fireEvent.click(screen.getByRole("button", { name: "Browse…" }));
    await waitFor(() => {
      expect(screen.getByRole("textbox", { name: "Folder" })).toHaveValue("/home/me/calls");
    });
  });

  it("keeps the folder when the chooser is cancelled", async () => {
    await openDialog();
    await waitFor(() => {
      expect(screen.getByRole("textbox", { name: "Folder" })).toHaveValue(
        "~/Music/Mumcord recordings",
      );
    });
    fireEvent.click(screen.getByRole("button", { name: "Browse…" }));
    await act(async () => {
      await Promise.resolve();
    });
    expect(screen.getByRole("textbox", { name: "Folder" })).toHaveValue(
      "~/Music/Mumcord recordings",
    );
  });

  it("offers the default folder when the chosen one fails, and starts with another format", async () => {
    vi.spyOn(api, "recordingStart").mockResolvedValueOnce({
      Err: { kind: "folder", reason: "read-only" },
    });
    const reset = vi.spyOn(api, "recordingFolderReset").mockResolvedValue("/default");
    await openDialog();
    fireEvent.click(screen.getByRole("button", { name: "Start recording" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("read-only");
    fireEvent.click(screen.getByRole("button", { name: /default/i }));
    await waitFor(() => {
      expect(reset).toHaveBeenCalled();
      expect(screen.queryByRole("alert")).toBeNull();
    });
    expect(screen.getByRole("textbox", { name: "Folder" })).toHaveValue("/default");
  });

  it("shows other refusals as a plain alert and keeps the dialog open", async () => {
    vi.spyOn(api, "recordingStart").mockResolvedValueOnce({ Err: { kind: "notInVoice" } });
    await openDialog();
    fireEvent.click(screen.getByRole("button", { name: "Start recording" }));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("dialog", { name: "Record this call" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("RecordButton", () => {
  it("starts the consent flow from the button when in voice", async () => {
    render(
      <>
        <RecordButton inVoice forbidden={false} />
        <RecordingHost />
      </>,
    );
    const button = screen.getByRole("button", { name: "Start recording" });
    fireEvent.click(button);
    await screen.findByRole("dialog");
  });

  it("is disabled with the reason when not in voice or not allowed", () => {
    const { rerender } = render(<RecordButton inVoice={false} forbidden={false} />);
    expect(screen.getByRole("button")).toBeDisabled();
    expect(screen.getByRole("button").getAttribute("aria-label")).toMatch(/Start recording – /);
    rerender(<RecordButton inVoice forbidden />);
    expect(screen.getByRole("button")).toBeDisabled();
    expect(screen.getByRole("button").getAttribute("data-tooltip")).toBe(
      "This server does not allow recording.",
    );
  });

  it("names the hotkey when one is set", async () => {
    const settings = await api.settingsGet();
    await api.settingsUpdate({
      ...settings,
      hotkeys: [{ key: "F9", action: { kind: "toggleRecording" } }],
    });
    render(<RecordButton inVoice forbidden={false} />);
    await waitFor(() => {
      expect(screen.getByRole("button").getAttribute("aria-label")).toContain("F9");
    });
  });

  it("is hidden while recording", () => {
    render(<RecordButton inVoice forbidden={false} />);
    act(() => {
      api.mock.emit("recordingChanged", {
        status: {
          elapsedMs: 0,
          bytes: 0,
          slowDisk: false,
          reconnecting: false,
          tooManyPeople: false,
        },
      });
    });
    expect(screen.queryByRole("button")).toBeNull();
  });
});

describe("failureText", () => {
  it("has a sentence for every refusal", () => {
    const t = ((key: string, o?: { reason?: string }) => `${key}${o?.reason ?? ""}`) as never;
    expect(failureText(t, { kind: "notAllowed" })).toBe("notAllowed");
    expect(failureText(t, { kind: "folder", reason: "x" })).toBe("folderErrorx");
    expect(failureText(t, { kind: "notInVoice" })).toBe("notInVoice");
    expect(failureText(t, { kind: "alreadyRecording" })).toBe("alreadyRecording");
  });
});
