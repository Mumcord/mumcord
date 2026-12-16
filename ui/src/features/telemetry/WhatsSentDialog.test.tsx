import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeAll, describe, expect, it, vi } from "vitest";
import type { TelemetryPreview } from "../../api";
import { applyLanguage } from "../../i18n";
import { axeViolations } from "../../test/axe";
import { stubDialog } from "../channels/testUtils";
import { WhatsSentDialog } from "./WhatsSentDialog";

beforeAll(async () => {
  stubDialog();
  await applyLanguage("en");
});

const FULL: TelemetryPreview = {
  install: {
    v: 1,
    app_version: "0.14.0",
    os: "windows",
    arch: "x86_64",
    kind: "update",
    from_version: "0.13.0",
  },
  installSource: "pending",
  metrics: {
    v: 1,
    system: {
      app_version: "0.14.0",
      os: "windows",
      os_version: "11",
      os_distro: "Windows 11 Pro",
      arch: "x86_64",
      cpu: "AMD Ryzen 7",
      cpu_model: "AMD Ryzen 7 5800X3D",
      ram_gb: 16,
      gpu: "NVIDIA GeForce RTX 40",
      gpu_model: "NVIDIA GeForce RTX 4070 Ti",
    },
    voice: { latency_ms: 42, packet_loss_pct: 0.4, realtime_audio: true, audio_health: "good" },
    connection: { duration_s: 4320, reconnects: 1, error_codes: ["connection_timeout"] },
    shares: [
      {
        kind: "screen",
        codec: "av1",
        width: 1920,
        height: 1080,
        fps: 30,
        encoder: "hardware",
        dropped_frames_pct: 0.2,
        duration_s: 1440,
      },
    ],
  },
  metricsSource: "last",
};

const MINIMAL: TelemetryPreview = {
  install: null,
  installSource: "example",
  metrics: { v: 1, system: { app_version: "0.14.0", os: "linux", arch: "aarch64" } },
  metricsSource: "example",
};

async function open(preview: TelemetryPreview, onClose = vi.fn()) {
  const view = render(<WhatsSentDialog onClose={onClose} load={() => Promise.resolve(preview)} />);
  const dialog = await screen.findByRole("dialog", { name: "What Mumcord sends" });
  await within(dialog).findByRole("heading", { name: "Install and update report" });
  return { dialog, view };
}

/** The value next to a label in the dialog's lists. */
function value(dialog: HTMLElement, label: string): string[] {
  return within(dialog)
    .getAllByText(label, { selector: "dt" })
    .map((term) => term.nextElementSibling?.textContent ?? "");
}

describe("WhatsSentDialog (#908)", () => {
  it("shows the values as sent, readable, including the exact hardware models", async () => {
    const { dialog } = await open(FULL);
    expect(value(dialog, "Kind")).toEqual(["Update from 0.13.0"]);
    expect(value(dialog, "Operating system")).toEqual(["Windows", "Windows 11"]);
    expect(value(dialog, "Edition or distribution")).toEqual(["Windows 11 Pro"]);
    expect(value(dialog, "Processor type")).toEqual(["x86-64", "x86-64"]);
    expect(value(dialog, "Processor model")).toEqual(["AMD Ryzen 7 5800X3D"]);
    expect(value(dialog, "Graphics card model")).toEqual(["NVIDIA GeForce RTX 4070 Ti"]);
    expect(value(dialog, "Memory")).toEqual(["16 GB"]);
    expect(value(dialog, "Latency")).toEqual(["42 ms"]);
    expect(value(dialog, "Packet loss")).toEqual(["0.4 %"]);
    expect(value(dialog, "Real-time audio")).toEqual(["Yes"]);
    expect(value(dialog, "Duration")).toEqual(["1 h 12 min", "24 min"]);
    expect(value(dialog, "Error codes")).toEqual(["connection_timeout"]);
    expect(value(dialog, "Video")).toEqual(["1080p, 30 fps"]);
    expect(value(dialog, "Encoder")).toEqual(["Hardware encoder"]);
    expect(within(dialog).getByRole("heading", { name: "Screen sharing" })).toBeInTheDocument();
    expect(
      within(dialog).getByText("These are the values of the report that is sent next."),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText("These are the values of your last connection."),
    ).toBeInTheDocument();
  });

  it("leaves out every value a report does not carry", async () => {
    const { dialog } = await open(MINIMAL);
    expect(within(dialog).getByText("Not sent on this system.")).toBeInTheDocument();
    expect(value(dialog, "Processor type")).toEqual(["ARM64"]);
    for (const label of ["Processor model", "Memory", "Latency", "Duration", "Kind"]) {
      expect(within(dialog).queryByText(label, { selector: "dt" })).toBeNull();
    }
    for (const group of ["Voice", "Connection", "Screen sharing", "Camera"]) {
      expect(within(dialog).queryByRole("heading", { name: group })).toBeNull();
    }
    expect(within(dialog).getByText(/^Example with this computer's values/)).toBeInTheDocument();
  });

  it("closes with Close and with Escape, and has no axe violations", async () => {
    const onClose = vi.fn();
    const { dialog } = await open(FULL, onClose);
    expect(await axeViolations(dialog)).toEqual([]);
    fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it("says so when the reports cannot be loaded", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(<WhatsSentDialog onClose={vi.fn()} load={() => Promise.reject(new Error("down"))} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("The reports could not be loaded.");
  });
});
