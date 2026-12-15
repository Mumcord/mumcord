import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type Settings } from "../../../api";
import { applyLanguage, i18n } from "../../../i18n";
import { axeViolations } from "../../../test/axe";
import { stubDialog } from "../../channels/testUtils";
import { baselineDraft, defaultDraft, resetSection } from "../changes";
import { searchSettings } from "../settingsIndex";
import { HelpImproveCard } from "./HelpImproveCard";
import { summaryLines } from "./privacySummary";

let settings: Settings;

beforeAll(() => {
  stubDialog();
});

beforeEach(async () => {
  await applyLanguage("en");
  const api = createMockApi();
  setApi(api);
  settings = await api.settingsGet();
});

afterEach(() => {
  setApi(undefined);
});

function telemetryLine(next: Settings): string | undefined {
  const t = i18n.getFixedT<"settings">("en", "settings");
  return summaryLines(next, t).find((line) => line.target.group === "helpImprove.title")?.text;
}

describe("HelpImproveCard (#908)", () => {
  it("shows both switches off and saves each one on its own", () => {
    const update = vi.fn();
    render(<HelpImproveCard settings={settings} update={update} />);
    expect(screen.getByText(/^Both are off\./)).toBeInTheDocument();
    const install = screen.getByRole("switch", { name: "Install and update reports" });
    const metrics = screen.getByRole("switch", { name: "Usage measurements" });
    expect(install).not.toBeChecked();
    expect(metrics).not.toBeChecked();
    fireEvent.click(install);
    expect(update).toHaveBeenLastCalledWith({ telemetryInstall: true });
    fireEvent.click(metrics);
    expect(update).toHaveBeenLastCalledWith({ telemetryMetrics: true });
  });

  it("says which ones are on", () => {
    const { rerender } = render(
      <HelpImproveCard settings={{ ...settings, telemetryInstall: true }} update={vi.fn()} />,
    );
    expect(screen.getByText(/^Install and update reports are on\./)).toBeInTheDocument();
    rerender(
      <HelpImproveCard
        settings={{ ...settings, telemetryInstall: true, telemetryMetrics: true }}
        update={vi.fn()}
      />,
    );
    expect(screen.getByText(/^Both are on\./)).toBeInTheDocument();
  });

  it("opens what is sent", async () => {
    const { container } = render(<HelpImproveCard settings={settings} update={vi.fn()} />);
    expect(await axeViolations(container)).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Show what's sent" }));
    const dialog = await screen.findByRole("dialog", { name: "What Mumcord sends" });
    expect(await within(dialog).findByText("NVIDIA GeForce RTX 4070 Ti")).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
  });

  it("adds a line to the privacy summary for every combination", () => {
    expect(telemetryLine(settings)).toBe("Mumcord sends no install reports or usage measurements.");
    expect(telemetryLine({ ...settings, telemetryInstall: true })).toBe(
      "Mumcord sends install and update reports, but no usage measurements.",
    );
    expect(telemetryLine({ ...settings, telemetryMetrics: true })).toBe(
      "Mumcord sends usage measurements, but no install reports.",
    );
    expect(telemetryLine({ ...settings, telemetryInstall: true, telemetryMetrics: true })).toBe(
      "Mumcord sends install and update reports and usage measurements.",
    );
  });

  it("is turned off by Reset section", async () => {
    const base = defaultDraft(await createMockApi().settingsDefault(), true);
    const current = {
      ...base,
      settings: { ...base.settings, telemetryInstall: true, telemetryMetrics: true },
    };
    const { draft } = resetSection(current, baselineDraft(base, null), "privacy");
    expect(draft.settings.telemetryInstall).toBe(false);
    expect(draft.settings.telemetryMetrics).toBe(false);
  });

  it("is found by the settings search", () => {
    const t = (key: string) => i18n.t(key, { ns: "settings" });
    for (const query of ["telemetry", "usage measurements"]) {
      const groups = searchSettings(query, t).map((hit) =>
        hit.kind === "section" ? hit.section : hit.entry.group,
      );
      expect(groups).toContain("helpImprove.title");
    }
  });
});
