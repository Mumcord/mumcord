import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../../../api";
import { applyLanguage } from "../../../../i18n";
import { EventsCard } from "../NotificationsSection";
import { SoundsHarness } from "./soundsTestHarness";

let api: MockApi;

async function renderEvents(seed: "demo" | "ready" | "themeOnly" = "demo") {
  api = createMockApi({ seed: seed === "themeOnly" ? "ready" : seed });
  setApi(api);
  if (seed === "themeOnly") {
    await api.settingsUpdate({
      ...(await api.settingsGet()),
      soundPack: null,
      soundTheme: "classic",
    });
  }
  render(<SoundsHarness api={api} initial={await api.settingsGet()} Card={EventsCard} />);
  if (seed === "demo") await screen.findAllByText("Lo-fi Desk");
}

/** The row of an event, found by its label. */
function row(label: string): HTMLElement {
  const element = screen
    .getAllByText(label)
    .map((text) => text.closest(".ntf-event"))
    .find((found) => found instanceof HTMLElement);
  if (!(element instanceof HTMLElement)) throw new Error(`no row for ${label}`);
  return element;
}

function openMenu(label: string): HTMLElement {
  fireEvent.click(screen.getByRole("button", { name: `More for ${label}` }));
  return screen.getByRole("menu", { name: `More for ${label}` });
}

const MESSAGE = "New message in your channel, a followed channel or a private chat";
const MENTION = "Someone mentions you";

beforeEach(async () => {
  await applyLanguage("en");
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("event rows", () => {
  it("name where each sound comes from and mark own files", async () => {
    await renderEvents();
    expect(row(MESSAGE)).toHaveTextContent("From Lo-fi Desk");
    expect(row(MESSAGE)).not.toHaveTextContent("Custom");
    expect(row(MENTION)).toHaveTextContent("Your file · pling-soft.wav");
    expect(row(MENTION)).toHaveTextContent("Custom");
    expect(row("Someone joins or leaves your channel")).toHaveTextContent(
      "Your file · door-bell.ogg",
    );
    expect(row("You quit Mumcord while in a voice channel")).toHaveTextContent(
      "From Rich · not in Lo-fi Desk",
    );
  });

  it("name the theme when no pack is chosen", async () => {
    await renderEvents("themeOnly");
    expect(row(MESSAGE)).toHaveTextContent("From Classic");
    expect(row(MESSAGE)).not.toHaveTextContent("not in");
  });

  it("offer only Replace sound for a sound that is not replaced", async () => {
    await renderEvents();
    const menu = openMenu(MESSAGE);
    expect(
      within(menu)
        .getAllByRole("menuitem")
        .map((item) => item.textContent),
    ).toEqual(["Replace sound"]);
  });

  it("reset an own sound to the source it then plays", async () => {
    await renderEvents();
    const menu = openMenu(MENTION);
    const reset = vi.spyOn(api, "customSoundReset");
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Reset to Lo-fi Desk" }));
    await waitFor(() => {
      expect(row(MENTION)).toHaveTextContent("From Lo-fi Desk");
    });
    expect(row(MENTION)).not.toHaveTextContent("Custom");
    expect(reset).toHaveBeenCalledWith(["mention"]);
  });

  it("explains a reset that failed", async () => {
    await renderEvents();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    api.mock.failNext("customSoundReset", "io");
    fireEvent.click(within(openMenu(MENTION)).getByRole("menuitem", { name: /^Reset to/ }));
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(row(MENTION)).toHaveTextContent("Custom");
  });
});

describe("Replace sound", () => {
  it("shows the file, previews it with the trim and uses it", async () => {
    await renderEvents();
    const pick = vi.spyOn(api, "customSoundPick");
    fireEvent.click(within(openMenu(MESSAGE)).getByRole("menuitem", { name: "Replace sound" }));
    const dialog = await screen.findByRole("dialog", { name: "Replace sound" });
    expect(pick).toHaveBeenCalledWith("Choose a sound file", "Sound files");
    expect(dialog).toHaveTextContent(`For: ${MESSAGE}`);
    expect(dialog).toHaveTextContent("door-bell.ogg");
    expect(dialog).toHaveTextContent("Ogg/Opus · 1.8 s · 88 KB");
    expect(within(dialog).getByRole("img", { name: "Waveform of door-bell.ogg" })).toBeTruthy();
    expect(dialog).toHaveTextContent("0 s1 s1.8 s");
    expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();

    const volume = within(dialog).getByRole("slider", { name: "Volume" });
    expect(volume).toHaveAttribute("min", "-12");
    expect(volume).toHaveAttribute("max", "6");
    expect(volume).toHaveAttribute("aria-valuetext", "0 dB");
    fireEvent.change(volume, { target: { value: "-4" } });
    expect(volume).toHaveAttribute("aria-valuetext", "-4 dB");
    fireEvent.change(volume, { target: { value: "3" } });
    expect(volume).toHaveAttribute("aria-valuetext", "+3 dB");

    const listen = vi.spyOn(api, "customSoundPreview");
    fireEvent.click(within(dialog).getByRole("button", { name: "Preview door-bell.ogg" }));
    expect(listen).toHaveBeenCalledWith(3);

    const save = vi.spyOn(api, "customSoundSave");
    fireEvent.click(within(dialog).getByRole("button", { name: "Use this sound" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(save).toHaveBeenCalledWith("message", 3);
    await waitFor(() => {
      expect(row(MESSAGE)).toHaveTextContent("Your file · door-bell.ogg");
    });
    expect(row(MESSAGE)).toHaveTextContent("Custom");
  });

  it("refuses a sound that is too long until another file is chosen", async () => {
    await renderEvents();
    api.mock.setCustomSoundPick("tooLong");
    fireEvent.click(within(openMenu(MESSAGE)).getByRole("menuitem", { name: "Replace sound" }));
    const dialog = await screen.findByRole("dialog", { name: "Replace sound" });
    expect(within(dialog).getByRole("alert")).toHaveTextContent(
      "This sound is 4.2 seconds long. Sounds can be at most 3 seconds. Shorten it and choose it again.",
    );
    expect(within(dialog).getByRole("button", { name: "Use this sound" })).toBeDisabled();
    expect(within(dialog).getByRole("slider", { name: "Volume" })).toBeDisabled();
    expect(within(dialog).queryByRole("button", { name: /^Preview/ })).not.toBeInTheDocument();

    api.mock.setCustomSoundPick("cancel");
    fireEvent.click(within(dialog).getByRole("button", { name: "Choose another file" }));
    await waitFor(() => {
      expect(screen.getByRole("dialog")).toHaveTextContent("long-chime.wav");
    });

    api.mock.setCustomSoundPick("ok");
    fireEvent.click(within(dialog).getByRole("button", { name: "Choose another file" }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Use this sound" })).toBeEnabled();
    });
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("opens nothing when the picker is cancelled and explains a failed picker", async () => {
    await renderEvents();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    api.mock.setCustomSoundPick("cancel");
    fireEvent.click(within(openMenu(MESSAGE)).getByRole("menuitem", { name: "Replace sound" }));
    await waitFor(() => {
      expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

    api.mock.failNext("customSoundPick", "io");
    fireEvent.click(within(openMenu(MESSAGE)).getByRole("menuitem", { name: "Replace sound" }));
    expect(await screen.findByRole("alert")).toBeInTheDocument();
  });

  it("keeps the dialog open with an error when saving fails", async () => {
    await renderEvents();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    fireEvent.click(within(openMenu(MESSAGE)).getByRole("menuitem", { name: "Replace sound" }));
    const dialog = await screen.findByRole("dialog", { name: "Replace sound" });
    api.mock.failNext("customSoundSave", "io");
    fireEvent.click(within(dialog).getByRole("button", { name: "Use this sound" }));
    expect(await within(dialog).findByRole("alert")).toBeInTheDocument();
    expect(row(MESSAGE)).toHaveTextContent("From Lo-fi Desk");
  });
});
