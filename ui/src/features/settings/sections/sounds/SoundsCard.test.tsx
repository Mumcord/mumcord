import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type Settings } from "../../../../api";
import { chooseOption } from "../../../../components/SelectTestUtils";
import { applyLanguage } from "../../../../i18n";
import { SoundsCard } from "./SoundsCard";
import { SoundsHarness } from "./soundsTestHarness";

let api: MockApi;

async function renderCard(seed: "demo" | "ready" = "demo"): Promise<Settings> {
  api = createMockApi({ seed });
  setApi(api);
  const settings = await api.settingsGet();
  render(<SoundsHarness api={api} initial={settings} Card={SoundsCard} />);
  await screen.findByRole("radio", { name: "Calm" });
  return settings;
}

const sources = () => screen.getByRole("radiogroup", { name: "Sound theme" });

beforeEach(async () => {
  await applyLanguage("en");
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("SoundsCard sources", () => {
  it("lists the built-in themes, the bundled packs and the imported pack", async () => {
    await renderCard();
    const cards = sources();
    expect(
      within(cards)
        .getAllByRole("radio")
        .map((radio) => radio.closest("label")?.textContent),
    ).toEqual(["Lo-fi", "Rich", "Classic", "Retro Arcade", "Calm", "Heeey", "Lo-fi Desk"]);
    expect(cards).toHaveTextContent("Built in · 8-bit");
    expect(cards).toHaveTextContent("Built in · calm tones");
    expect(cards).toHaveTextContent("Built in · lo-fi");
    expect(cards).toHaveTextContent("Imported · 18 of 29");
    expect(within(cards).getByRole("radio", { name: "Lo-fi Desk" })).toBeChecked();
    expect(within(cards).getByRole("radio", { name: "Rich" })).not.toBeChecked();
    // Only imported packs can be removed.
    expect(screen.getByRole("button", { name: "Remove Lo-fi Desk" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Remove Calm" })).not.toBeInTheDocument();
  });

  it("chooses a pack, a theme and the fallback of a pack", async () => {
    await renderCard();
    const fallback = screen.getByRole("combobox", {
      name: "Sounds that Lo-fi Desk doesn't have come from",
    });
    expect(fallback).toHaveTextContent("Rich");
    chooseOption(fallback, "Classic");
    await waitFor(async () => {
      expect((await api.settingsGet()).soundTheme).toBe("classic");
    });

    fireEvent.click(within(sources()).getByRole("radio", { name: "Calm" }));
    await waitFor(async () => {
      expect((await api.settingsGet()).soundPack).toBe("calm");
    });
    expect(
      screen.getByRole("combobox", { name: "Sounds that Calm doesn't have come from" }),
    ).toBeInTheDocument();

    fireEvent.click(within(sources()).getByRole("radio", { name: "Rich" }));
    await waitFor(async () => {
      const saved = await api.settingsGet();
      expect([saved.soundPack, saved.soundTheme]).toEqual([null, "rich"]);
    });
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();
  });

  it("offers every complete pack as the fallback, never the chosen or a partial one", async () => {
    await renderCard();
    const combobox = (pack: string) =>
      screen.getByRole("combobox", { name: `Sounds that ${pack} doesn't have come from` });
    fireEvent.click(combobox("Lo-fi Desk"));
    // Heeey and Lo-fi Desk do not have all sounds.
    expect(screen.getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Rich",
      "Classic",
      "Retro Arcade",
      "Calm",
      "Lo-fi",
    ]);
    fireEvent.click(screen.getByRole("option", { name: "Calm" }));
    await waitFor(async () => {
      expect((await api.settingsGet()).soundFallbackPack).toBe("calm");
    });
    expect(combobox("Lo-fi Desk")).toHaveTextContent("Calm");

    // Choosing the fallback itself: it cannot fill its own gaps.
    fireEvent.click(within(sources()).getByRole("radio", { name: "Calm" }));
    await waitFor(async () => {
      const saved = await api.settingsGet();
      expect([saved.soundPack, saved.soundFallbackPack]).toEqual(["calm", null]);
    });
    expect(combobox("Calm")).toHaveTextContent("Rich");
  });

  it("plays the fallback pack after the chosen pack was removed", async () => {
    await renderCard();
    chooseOption(screen.getByRole("combobox"), "Calm");
    await waitFor(async () => {
      expect((await api.settingsGet()).soundFallbackPack).toBe("calm");
    });
    fireEvent.click(screen.getByRole("button", { name: "Remove Lo-fi Desk" }));
    await waitFor(() => {
      expect(within(sources()).getByRole("radio", { name: "Calm" })).toBeChecked();
    });
  });

  it("previews themes and packs", async () => {
    await renderCard();
    const theme = vi.spyOn(api, "audioPreviewSoundTheme");
    const pack = vi.spyOn(api, "soundPackPreview");
    fireEvent.click(screen.getByRole("button", { name: "Preview Classic" }));
    fireEvent.click(screen.getByRole("button", { name: "Preview Retro Arcade" }));
    expect(theme).toHaveBeenCalledWith("classic");
    expect(pack).toHaveBeenCalledWith("retro-arcade");
  });

  it("logs a failed preview and a failed pack list", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    api = createMockApi({ seed: "demo" });
    setApi(api);
    vi.spyOn(api, "soundPacksList").mockRejectedValueOnce(new Error("disk"));
    vi.spyOn(api, "audioPreviewSoundTheme").mockRejectedValue(new Error("no audio"));
    render(<SoundsHarness api={api} initial={await api.settingsGet()} Card={SoundsCard} />);
    await waitFor(() => {
      expect(error).toHaveBeenCalledWith("Listing the sound packs failed", expect.any(Error));
    });
    expect(screen.queryByRole("radio", { name: "Calm" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Preview Rich" }));
    await waitFor(() => {
      expect(error).toHaveBeenCalledWith("Previewing the sound theme failed", expect.any(Error));
    });
  });

  it("removes an imported pack from its card and falls back to its theme", async () => {
    await renderCard();
    fireEvent.click(screen.getByRole("button", { name: "Remove Lo-fi Desk" }));
    await waitFor(() => {
      expect(screen.queryByRole("radio", { name: "Lo-fi Desk" })).not.toBeInTheDocument();
    });
    await waitFor(() => {
      expect(within(sources()).getByRole("radio", { name: "Rich" })).toBeChecked();
    });
  });

  it("explains a removal that failed", async () => {
    await renderCard();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    api.mock.failNext("soundPackRemove", "io");
    fireEvent.click(screen.getByRole("button", { name: "Remove Lo-fi Desk" }));
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "Lo-fi Desk" })).toBeChecked();
  });
});

describe("Import sound pack", () => {
  it("shows the pack, its left-out, quieter and missing sounds and installs it", async () => {
    await renderCard("ready");
    const pending = vi.spyOn(api, "soundPackPreviewPending");
    fireEvent.click(screen.getByRole("button", { name: "Import sound pack" }));
    const dialog = await screen.findByRole("dialog", { name: "Import sound pack" });
    expect(dialog).toHaveTextContent("night-owl-1.2.mcsounds");
    expect(dialog).toHaveTextContent("Night Owl");
    expect(dialog).toHaveTextContent("by Alex · version 1.2 · 9 of 29 sounds");
    expect(dialog).toHaveTextContent(
      "2 sounds were longer than 3 seconds or larger than 1 MB and were left out. Their events use Rich.",
    );
    expect(dialog).toHaveTextContent("1 sound was too loud and was made quieter.");
    const list = within(dialog).getByRole("list", { name: "Sounds in this pack" });
    const kicked = within(list).getByText("You are kicked from a server").closest("li");
    expect(kicked).toHaveTextContent("Made quieter");
    expect(kicked).toHaveTextContent("1.1 s");
    expect(within(list).getByText("Someone joins your channel")).toBeInTheDocument();
    expect(
      within(list).getByText("You switch to another channel while in voice").closest("li"),
    ).toHaveTextContent("Too long: 5.2 s");
    expect(within(list).getByText("Someone mentions you").closest("li")).toHaveTextContent(
      "Too large",
    );
    expect(dialog).toHaveTextContent("Skipped files Mumcord doesn't know: fanfare.ogg");
    const missing = within(dialog).getByRole("list", {
      name: "Not in this pack",
    });
    expect(within(missing).getByText("You quit Mumcord while in a voice channel")).toBeTruthy();
    expect(dialog).toHaveTextContent("Your own replaced sounds stay as they are.");
    expect(dialog).not.toHaveTextContent("replaces version");

    fireEvent.click(
      within(dialog).getByRole("button", { name: "Preview You join a channel for voice" }),
    );
    expect(pending).toHaveBeenCalledWith("voice_join");

    fireEvent.click(within(dialog).getByRole("button", { name: "Install" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(await screen.findByRole("radio", { name: "Night Owl" })).toBeChecked();
    expect((await api.settingsGet()).soundPack).toBe("night-owl");

    // Importing it again says which version it replaces.
    fireEvent.click(screen.getByRole("button", { name: "Import sound pack" }));
    expect(await screen.findByRole("dialog")).toHaveTextContent(
      "You already have this pack. Installing replaces version 1.2.",
    );
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("passes the translated picker texts and does nothing when the picker is cancelled", async () => {
    await renderCard();
    const pick = vi.spyOn(api, "soundPackPick");
    api.mock.setSoundPackPick("cancel");
    fireEvent.click(screen.getByRole("button", { name: "Import sound pack" }));
    await waitFor(() => {
      expect(pick).toHaveBeenCalledWith("Choose a sound pack", "Sound packs");
    });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("lists every problem of an invalid pack and lets the user choose another file", async () => {
    await renderCard();
    api.mock.setSoundPackPick("invalid");
    fireEvent.click(screen.getByRole("button", { name: "Import sound pack" }));
    const dialog = await screen.findByRole("dialog", { name: "Import sound pack" });
    expect(dialog).toHaveTextContent("my-sounds.zip");
    const problems = within(dialog).getByRole("alert");
    expect(problems).toHaveTextContent("This file isn't a sound pack Mumcord can use.");
    expect(problems).toHaveTextContent("The pack description (manifest.json) is missing.");
    expect(problems).toHaveTextContent("“alarm.aiff”: this audio format isn't supported.");
    expect(dialog).toHaveTextContent("Nothing was installed.");

    api.mock.setSoundPackPick("ok");
    fireEvent.click(within(dialog).getByRole("button", { name: "Choose another file" }));
    expect(await screen.findByRole("button", { name: "Install" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

    api.mock.setSoundPackPick("invalid");
    fireEvent.click(screen.getByRole("button", { name: "Import sound pack" }));
    fireEvent.click(await screen.findByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("explains a picker and an install that failed", async () => {
    await renderCard();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    api.mock.failNext("soundPackPick", "io");
    fireEvent.click(screen.getByRole("button", { name: "Import sound pack" }));
    expect(await screen.findByRole("alert")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Import sound pack" }));
    const dialog = await screen.findByRole("dialog");
    api.mock.failNext("soundPackInstall", "io");
    fireEvent.click(within(dialog).getByRole("button", { name: "Install" }));
    expect(await within(dialog).findByRole("alert")).toBeInTheDocument();
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });
});

describe("Manage packs", () => {
  const openManage = async () => {
    fireEvent.click(screen.getByRole("button", { name: "Manage packs" }));
    return screen.findByRole("dialog", { name: "Sound packs" });
  };

  it("lists imported and built-in packs, uses one and removes one", async () => {
    await renderCard();
    const dialog = await openManage();
    const imported = within(dialog).getByRole("list", { name: "Installed packs" });
    expect(imported).toHaveTextContent("Lo-fi Desk");
    expect(imported).toHaveTextContent("In use");
    expect(imported).toHaveTextContent("by Mira · version 2.0 · 18 of 29 sounds · 780 KB");
    const builtIn = within(dialog).getByRole("list", { name: "Built in" });
    expect(
      within(builtIn)
        .getAllByRole("listitem")
        .map((row) => row.querySelector("p")?.textContent),
    ).toEqual(["Rich", "Classic", "Retro Arcade", "Calm", "Lo-fi", "Heeey"]);
    expect(builtIn).toHaveTextContent("Fuller sounds");
    expect(within(builtIn).queryByRole("button", { name: /^Remove/ })).not.toBeInTheDocument();

    const preview = vi.spyOn(api, "audioPreviewSoundTheme");
    fireEvent.click(within(builtIn).getByRole("button", { name: "Preview Rich" }));
    expect(preview).toHaveBeenCalledWith("rich");

    fireEvent.click(within(builtIn).getByRole("button", { name: "Use Calm" }));
    await waitFor(() => {
      expect(within(builtIn).getByText("Calm").closest("li")).toHaveTextContent("In use");
    });
    fireEvent.click(within(builtIn).getByRole("button", { name: "Use Classic" }));
    await waitFor(async () => {
      const saved = await api.settingsGet();
      expect([saved.soundPack, saved.soundTheme]).toEqual([null, "classic"]);
    });

    fireEvent.click(within(imported).getByRole("button", { name: "Remove Lo-fi Desk" }));
    expect(await within(dialog).findByText("No imported packs yet.")).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Done" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("resets all own sounds", async () => {
    await renderCard();
    const dialog = await openManage();
    expect(dialog).toHaveTextContent(
      "You replaced 2 sounds with your own files. They play whatever pack you use.",
    );
    const reset = vi.spyOn(api, "customSoundReset");
    fireEvent.click(within(dialog).getByRole("button", { name: "Reset all" }));
    await waitFor(() => {
      expect(dialog).not.toHaveTextContent("You replaced");
    });
    expect(reset).toHaveBeenCalledWith(["channelJoins", "mention"]);
    expect((await api.settingsGet()).customSounds).toEqual([]);
  });

  it("shows a failed removal inside the dialog", async () => {
    await renderCard();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const dialog = await openManage();
    api.mock.failNext("soundPackRemove", "io");
    fireEvent.click(within(dialog).getByRole("button", { name: "Remove Lo-fi Desk" }));
    expect(await within(dialog).findByRole("alert")).toBeInTheDocument();
  });

  it("starts an import from the dialog", async () => {
    await renderCard();
    const dialog = await openManage();
    fireEvent.click(within(dialog).getByRole("button", { name: "Import sound pack" }));
    expect(await screen.findByRole("dialog", { name: "Import sound pack" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "Sound packs" })).not.toBeInTheDocument();
  });
});
