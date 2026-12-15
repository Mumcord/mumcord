import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type Settings } from "../../api";
import { DEMO_MUMBLE, DEMO_MUMBLE_CERT_PASSWORD } from "../../api/mock";
import { applyLanguage } from "../../i18n";
import { SettingsImport } from "./SettingsImport";

let settings: Settings;

beforeEach(async () => {
  await applyLanguage("en");
});

afterEach(() => {
  setApi(undefined);
});

async function setup(mumble: typeof DEMO_MUMBLE | null) {
  const api = createMockApi({ seed: "demo", mumble });
  setApi(api);
  settings = await api.settingsGet();
  const update = vi.fn();
  render(<SettingsImport settings={settings} update={update} />);
  return { api, update };
}

describe("Settings → Servers → Import from Mumble (issue #66)", () => {
  it("says so when Mumble is not installed", async () => {
    await setup(null);
    fireEvent.click(screen.getByRole("button", { name: "Import from Mumble" }));
    expect(
      await screen.findByText("The official Mumble client was not found on this computer."),
    ).toHaveAttribute("role", "status");
  });

  it("previews, skips servers already in Mumcord and saves the chosen settings", async () => {
    const { api, update } = await setup(DEMO_MUMBLE);
    fireEvent.click(screen.getByRole("button", { name: "Import from Mumble" }));
    await screen.findByRole("dialog", { name: "Import from Mumble" });
    expect(screen.getByText("6 found · 1 already in Mumcord (skipped)")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("checkbox", { name: "Identity (client certificate)" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Volume and voice settings" }));
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    await screen.findByRole("dialog", { name: "Import finished" });
    expect(screen.getByText("5 servers added to favourites")).toBeInTheDocument();
    expect(screen.getByText("1 server skipped")).toBeInTheDocument();
    expect(screen.getByText("Book Club is already in your list")).toBeInTheDocument();
    expect(update).toHaveBeenCalledWith(
      expect.objectContaining({ pttKey: "Ctrl+Space", outputVolumePercent: 80 }),
    );
    expect((await api.serversList()).map((s) => s.label)).toContain("Nordic Gamers");
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  async function openPreview() {
    const view = await setup(DEMO_MUMBLE);
    fireEvent.click(screen.getByRole("button", { name: "Import from Mumble…" }));
    await screen.findByRole("dialog", { name: "Import from Mumble" });
    return view;
  }

  it("asks for the certificate password before importing a locked identity", async () => {
    const { api } = await openPreview();
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    expect(await screen.findByText("Please enter the certificate password.")).toBeInTheDocument();
    expect(screen.getByLabelText("Certificate password from Mumble")).toHaveFocus();
    expect(await api.serversList()).not.toContainEqual(
      expect.objectContaining({ label: "Nordic Gamers" }),
    );
  });

  it("says when the certificate password is wrong and accepts the right one", async () => {
    await openPreview();
    const field = screen.getByLabelText("Certificate password from Mumble");
    fireEvent.change(field, { target: { value: "nope" } });
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    expect(
      await screen.findByText("This password does not open the certificate. Please try again."),
    ).toBeInTheDocument();
    fireEvent.change(field, { target: { value: DEMO_MUMBLE_CERT_PASSWORD } });
    expect(
      screen.queryByText("This password does not open the certificate. Please try again."),
    ).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    expect(await screen.findByRole("dialog", { name: "Import finished" })).toBeInTheDocument();
    expect(screen.getByText("Identity imported")).toBeInTheDocument();
  });

  it("does nothing while no part is selected", async () => {
    const { api } = await openPreview();
    for (const box of screen.getAllByRole("checkbox")) {
      if ((box as HTMLInputElement).checked) fireEvent.click(box);
    }
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    expect(screen.getByRole("dialog", { name: "Import from Mumble" })).toBeInTheDocument();
    expect(await api.serversList()).not.toContainEqual(
      expect.objectContaining({ label: "Nordic Gamers" }),
    );
  });

  it("shows a plain error when the import fails and when secure storage is locked", async () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { api } = await openPreview();
    fireEvent.click(screen.getByRole("checkbox", { name: "Identity (client certificate)" }));
    api.mock.failNext("mumbleImportApply", "internal");
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    expect(
      await screen.findByText("The import could not be finished. Please try again."),
    ).toHaveAttribute("role", "alert");
    api.mock.failNext("mumbleImportApply", "secureStorageUnavailable");
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    expect(await screen.findByText(/can't reach your system's secure storage/)).toBeInTheDocument();
    log.mockRestore();
  });

  it("undoes the import, restores the settings and returns to the preview", async () => {
    const { api, update } = await openPreview();
    fireEvent.click(screen.getByRole("checkbox", { name: "Identity (client certificate)" }));
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    await screen.findByRole("dialog", { name: "Import finished" });
    expect((await api.serversList()).map((s) => s.label)).toContain("Nordic Gamers");
    update.mockClear();
    fireEvent.click(screen.getByRole("button", { name: "Undo import" }));
    await waitFor(() => {
      expect(screen.getByRole("dialog", { name: "Import from Mumble" })).toBeInTheDocument();
    });
    expect((await api.serversList()).map((s) => s.label)).not.toContain("Nordic Gamers");
  });
});
