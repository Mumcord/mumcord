import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type Settings } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { OtherAppsGroup } from "./OtherAppsGroup";

let api: MockApi;
let settings: Settings;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
  settings = await api.settingsGet();
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

/** The card with its own settings state, as the settings screen keeps it. */
function Stateful({ initial }: { initial: Settings }) {
  const [current, setCurrent] = useState(initial);
  return (
    <OtherAppsGroup
      settings={current}
      update={(patch) => {
        setCurrent((before) => ({ ...before, ...patch }));
      }}
    />
  );
}

describe("OtherAppsGroup (spec 28)", () => {
  it("is off by default with the slider and own-voice switch disabled", async () => {
    const update = vi.fn();
    render(<OtherAppsGroup settings={settings} update={update} />);
    const main = screen.getByRole("switch", { name: "Lower other apps while people talk" });
    expect(main).not.toBeChecked();
    expect(screen.getByRole("slider", { name: "Lowered volume" })).toBeDisabled();
    expect(screen.getByRole("switch", { name: "Also lower them while I talk" })).toBeDisabled();
    await screen.findByText(/works with PipeWire and PulseAudio/u);
    fireEvent.click(main);
    expect(update).toHaveBeenCalledWith({ otherAppsDucking: true });
  });

  it("adds running apps and typed names to the list and removes them", async () => {
    render(<Stateful initial={{ ...settings, otherAppsDucking: true }} />);
    fireEvent.click(await screen.findByRole("button", { name: "Manage…" }));
    expect(screen.getByRole("button", { name: "Done" })).toHaveFocus();
    fireEvent.click(await screen.findByRole("button", { name: "Add Spotify" }));
    expect(screen.getByText("Never lowered (1)")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Add Spotify" })).toBeNull();
    fireEvent.change(screen.getByRole("textbox", { name: "Add by name" }), {
      target: { value: "  obs  " },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    expect(screen.getByText("Never lowered (2)")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Remove Spotify" }));
    expect(screen.getByText("Never lowered (1)")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    const manage = screen.getByRole("button", { name: "1 app · Manage…" });
    expect(manage).toHaveFocus();
  });

  it("says why it is not available and disables everything", async () => {
    vi.spyOn(api, "otherAppsAvailability").mockResolvedValue("notOnThisSystem");
    render(<OtherAppsGroup settings={settings} update={vi.fn()} />);
    expect(await screen.findByText("Not available")).toBeInTheDocument();
    expect(screen.getByText("Not available on macOS.")).toBeInTheDocument();
    expect(
      screen.getByRole("switch", { name: /Lower other apps while people talk/u }),
    ).toBeDisabled();
    expect(screen.queryByRole("button", { name: /Manage/u })).toBeNull();
  });
});
