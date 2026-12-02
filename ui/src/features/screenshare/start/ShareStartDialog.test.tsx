import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type SharePreview } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { axeViolations } from "../../../test/axe";
import { stubDialog } from "../../channels/testUtils";
import { ShareStartDialog } from "./ShareStartDialog";

let api: MockApi;

beforeAll(async () => {
  stubDialog();
  await applyLanguage("en");
});

beforeEach(() => {
  api = createMockApi();
  setApi(api);
});

const PREVIEW: SharePreview = {
  quality: "1080p30",
  width: 1920,
  height: 1080,
  fps: 30,
  kbps: 4000,
  encoder: { codec: "av1", gpu: null },
  softwareWarning: false,
  av1Skipped: null,
  path: { kind: "broadcast", maxViewers: 25 },
  cpuCores: null,
};

// jest-dom matches the description against an asymmetric matcher, but its types only allow a
// string or RegExp and vitest types `expect.stringContaining` as `any`.
function containing(text: string): string {
  return expect.stringContaining(text) as string;
}

function previewWith(patch: Partial<SharePreview>) {
  return vi.spyOn(api, "screenSharePreview").mockResolvedValue({ ...PREVIEW, ...patch });
}

async function open() {
  const onCancel = vi.fn();
  const onConfirm = vi.fn();
  const view = render(<ShareStartDialog serverId={1} onCancel={onCancel} onConfirm={onConfirm} />);
  const dialog = await screen.findByRole(
    "dialog",
    { name: "Share your screen" },
    { timeout: 5000 },
  );
  return { dialog, onCancel, onConfirm, view };
}

const viewersGet = () => screen.getByRole("status");

/** Picks an option of one of the dialog's themed dropdowns (#591). */
function choose(name: string, option: string | RegExp): void {
  fireEvent.click(screen.getByRole("combobox", { name }));
  fireEvent.click(screen.getByRole("option", { name: option }));
}

describe("ShareStartDialog", () => {
  it("opens with the defaults of Settings → Screen sharing", async () => {
    await api.settingsUpdate({
      ...(await api.settingsGet()),
      screenResolution: "1440",
      screenFps: "60",
      screenOptimize: "text",
      screenCodec: "vp9",
      screenUploadLimit: "10",
      screenSound: false,
    });
    await open();
    expect(screen.getByRole("button", { name: "1440p" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "60 fps" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("radio", { name: /Sharp text/ })).toBeChecked();
    expect(screen.getByRole("combobox", { name: "Codec" })).toHaveTextContent("VP9");
    expect(screen.getByRole("combobox", { name: "Upload limit" })).toHaveTextContent("10 Mbit/s");
    expect(screen.getByRole("switch", { name: "Sound" })).not.toBeChecked();
  });

  it("hides the 4K option", async () => {
    await open();
    expect(screen.queryByRole("button", { name: "Source" })).toBeNull();
  });

  it("shows the Sound switch with its info line on every system", async () => {
    vi.spyOn(api, "screenShareSoundSupport").mockResolvedValue(null);
    await open();
    const sound = screen.getByRole("switch", { name: "Sound" });
    expect(sound).toBeEnabled();
    expect(sound).toHaveAccessibleDescription(
      "Whole screen: desktop sound without Mumcord. One window: only that app's sound.",
    );
    expect(screen.queryByText(/^No sound:/)).toBeNull();
  });

  it.each([
    ["osTooOld", "windows x86_64", "No sound: needs Windows 10 version 2004 or newer"],
    ["osTooOld", "macos aarch64", "No sound: needs macOS 13 or newer"],
    ["noPipeWire", "linux x86_64", "No sound: needs PipeWire"],
  ] as const)(
    "shows the switch off and disabled with a note for %s on %s",
    async (reason, os, note) => {
      vi.spyOn(api, "screenShareSoundSupport").mockResolvedValue(reason);
      const info = await api.appInfo();
      vi.spyOn(api, "appInfo").mockResolvedValue({ ...info, os });
      const { view } = await open();
      const sound = screen.getByRole("switch", { name: "Sound" });
      expect(sound).toBeDisabled();
      expect(sound).not.toBeChecked();
      expect(sound).toHaveAccessibleDescription(containing(note));
      expect(screen.getByText(note)).toBeInTheDocument();
      expect(await axeViolations(view.container)).toEqual([]);
    },
  );

  it("keeps the stored sound choice when sound is unavailable", async () => {
    vi.spyOn(api, "screenShareSoundSupport").mockResolvedValue("noPipeWire");
    previewWith({});
    const { onConfirm } = await open();
    fireEvent.click(screen.getByRole("button", { name: "Choose what to share" }));
    expect(onConfirm).toHaveBeenCalledWith(expect.objectContaining({ sound: true }));
  });

  it("does not treat a failed capture as missing support", async () => {
    vi.spyOn(api, "screenShareSoundSupport").mockResolvedValue("captureFailed");
    await open();
    expect(screen.getByRole("switch", { name: "Sound" })).toBeEnabled();
  });

  it("shows what viewers get and sends it once through the relay", async () => {
    previewWith({});
    await open();
    await waitFor(() => {
      expect(viewersGet()).toHaveTextContent(
        "Viewers get: up to 1080p · 30 fps · AV1 · about 4 Mbit/s",
      );
    });
    expect(viewersGet()).toHaveTextContent(
      "Sent once through the server's relay, which passes it on to up to 25 viewers. Viewers on an older Mumcord get VP9.",
    );
  });

  it("says one copy per viewer without fan-out and keeps small rates to one decimal", async () => {
    previewWith({
      height: 720,
      fps: 15,
      kbps: 1200,
      encoder: { codec: "vp9", gpu: null },
      path: { kind: "copies", maxViewers: 8 },
    });
    await open();
    await waitFor(() => {
      expect(viewersGet()).toHaveTextContent("up to 720p · 15 fps · VP9 · about 1.2 Mbit/s");
    });
    expect(viewersGet()).toHaveTextContent("One copy per viewer, up to 8.");
    expect(viewersGet()).not.toHaveTextContent("older Mumcord");
  });

  it("asks again for every change and names the encoder of each codec option", async () => {
    const preview = vi
      .spyOn(api, "screenSharePreview")
      .mockImplementation((_server, _choice, codec) =>
        Promise.resolve({
          ...PREVIEW,
          encoder: codec === "vp9" ? { codec: "vp9", gpu: null } : { codec: "av1", gpu: "nvidia" },
        }),
      );
    await open();
    const codec = screen.getByRole("combobox", { name: "Codec" });
    await waitFor(() => {
      expect(codec).toHaveTextContent("Auto: AV1 (graphics card)");
    });
    fireEvent.click(codec);
    expect(screen.getByRole("option", { name: "VP9" })).toBeInTheDocument();
    fireEvent.keyDown(codec, { key: "Escape" });
    fireEvent.click(screen.getByRole("button", { name: "720p" }));
    fireEvent.click(screen.getByRole("radio", { name: /Smooth motion/ }));
    await waitFor(() => {
      expect(preview).toHaveBeenCalledWith(
        1,
        { resolution: "720", fps: "30", optimize: "motion", uploadLimit: "auto" },
        "vp9",
      );
    });
    expect(screen.getByRole("button", { name: "720p" })).toHaveAttribute("aria-pressed", "true");
    expect(
      screen.getByText("Uses your graphics card, so sharing costs almost no CPU."),
    ).toBeVisible();
  });

  it("says how many cores the software encoder takes", async () => {
    previewWith({ cpuCores: { used: 3, total: 8 } });
    await open();
    const codec = screen.getByRole("combobox", { name: "Codec" });
    await waitFor(() => {
      expect(codec).toHaveAccessibleDescription(
        containing("Uses the processor: about 3 of 8 cores."),
      );
    });
  });

  it("names no core count when the engine does not know it", async () => {
    previewWith({});
    await open();
    await waitFor(() => {
      expect(viewersGet()).toHaveTextContent("Viewers get");
    });
    expect(screen.queryByText(/Uses the processor/)).toBeNull();
  });

  it.each([
    [
      { av1Skipped: "aboveSoftwareLimit" as const },
      "AV1 in software is limited to 1080p30 on this PC",
    ],
    [{ av1Skipped: "tooHeavy" as const }, "AV1 on the processor can't keep up on this PC"],
    [{ av1Skipped: "onBattery" as const }, "while your computer runs on battery"],
    [{ softwareWarning: true }, "AV1 runs on the processor here, with a higher CPU load."],
  ])("explains the encoder choice (%o)", async (patch, text) => {
    previewWith(patch);
    await open();
    const codec = screen.getByRole("combobox", { name: "Codec" });
    await waitFor(() => {
      expect(codec).toHaveAccessibleDescription(containing(text));
    });
  });

  it("notes the software limit for a manual AV1 pick above 1080p30", async () => {
    previewWith({});
    await open();
    // The options are Auto, AV1 and VP9, in that order; the fixture names every encoder AV1.
    fireEvent.click(screen.getByRole("combobox", { name: "Codec" }));
    fireEvent.click(screen.getAllByRole("option")[1] as HTMLElement);
    fireEvent.click(screen.getByRole("button", { name: "60 fps" }));
    expect(
      await screen.findByText(/AV1 in software is limited to 1080p30 on this PC\./),
    ).toBeVisible();
  });

  it("starts with the picks and stores them only when asked to", async () => {
    const save = vi.spyOn(api, "settingsUpdate");
    const { onConfirm } = await open();
    fireEvent.click(screen.getByRole("button", { name: "1080p" }));
    choose("Upload limit", "5 Mbit/s");
    fireEvent.click(screen.getByRole("button", { name: "Choose what to share" }));
    expect(onConfirm).toHaveBeenCalledWith({
      choice: { resolution: "1080", fps: "30", optimize: "balanced", uploadLimit: "5" },
      codec: "auto",
      sound: true,
    });
    expect(save).not.toHaveBeenCalled();
  });

  it("stores the picks as the new defaults with Use these settings next time", async () => {
    const { onConfirm } = await open();
    fireEvent.click(screen.getByRole("button", { name: "15 fps" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Use these settings next time" }));
    fireEvent.click(screen.getByRole("button", { name: "Choose what to share" }));
    expect(onConfirm).toHaveBeenCalled();
    await waitFor(async () => {
      expect((await api.settingsGet()).screenFps).toBe("15");
    });
  });

  it("starts with Enter and focuses the default button", async () => {
    const { onConfirm } = await open();
    const confirm = screen.getByRole("button", { name: "Choose what to share" });
    expect(confirm).toHaveFocus();
    fireEvent.submit(confirm);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("cancels with Cancel and Escape without starting", async () => {
    const { dialog, onCancel, onConfirm } = await open();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    act(() => {
      dialog.dispatchEvent(new Event("cancel", { cancelable: true }));
    });
    expect(onCancel).toHaveBeenCalledTimes(2);
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it("falls back to the spec defaults when the settings cannot be read", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    api.mock.failNext("settingsGet", "internal", "db locked");
    await open();
    expect(screen.getByRole("button", { name: "Auto" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "30 fps" })).toHaveAttribute("aria-pressed", "true");
  });

  it("has no accessibility violations", async () => {
    previewWith({});
    const { view } = await open();
    await waitFor(() => {
      expect(viewersGet()).toHaveTextContent("Viewers get");
    });
    expect(await axeViolations(view.container)).toEqual([]);
  });
});
