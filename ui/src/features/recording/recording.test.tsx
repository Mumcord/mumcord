import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../api";
import "../../i18n";
import { toggleRecording } from "./recordingActions";
import { formatBytes, formatElapsed, sizePerHourMb } from "./recordingFormat";
import { RecordingHost, RecordingStrip } from "./RecordingParts";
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
