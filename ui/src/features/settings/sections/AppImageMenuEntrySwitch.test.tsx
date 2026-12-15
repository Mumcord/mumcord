import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { AppImageMenuEntrySwitch } from "./AppImageMenuEntrySwitch";

let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

const toggle = () =>
  screen.findByRole<HTMLInputElement>("switch", { name: /Add Mumcord to the app menu/ });

describe("AppImageMenuEntrySwitch", () => {
  it("is off until the user asked for the entry, and turning it on writes the entry and the choice", async () => {
    const add = vi.spyOn(api, "appimageMenuEntryAdd");
    const update = vi.spyOn(api, "settingsUpdate");
    render(<AppImageMenuEntrySwitch />);
    const input = await toggle();
    expect(input.checked).toBe(false);
    fireEvent.click(input);
    await waitFor(() => {
      expect(input.checked).toBe(true);
    });
    expect(add).toHaveBeenCalled();
    expect(update).toHaveBeenCalledWith(expect.objectContaining({ appimageMenuEntry: "yes" }));
  });

  it("starts on when the choice was saved, and turning it off does not write the entry", async () => {
    const settings = await api.settingsGet();
    await api.settingsUpdate({ ...settings, appimageMenuEntry: "yes" });
    const add = vi.spyOn(api, "appimageMenuEntryAdd");
    const update = vi.spyOn(api, "settingsUpdate");
    render(<AppImageMenuEntrySwitch />);
    const input = await toggle();
    expect(input.checked).toBe(true);
    fireEvent.click(input);
    await waitFor(() => {
      expect(input.checked).toBe(false);
    });
    expect(add).not.toHaveBeenCalled();
    expect(update).toHaveBeenCalledWith(expect.objectContaining({ appimageMenuEntry: "no" }));
  });

  it("tells the user when writing the entry fails and keeps the switch off", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "appimageMenuEntryAdd").mockRejectedValue(new Error("read-only"));
    render(<AppImageMenuEntrySwitch />);
    const input = await toggle();
    fireEvent.click(input);
    expect(await screen.findByRole("alert")).toHaveProperty(
      "textContent",
      "That did not work. Please try again.",
    );
    expect(input.checked).toBe(false);
  });

  it("shows nothing when the settings cannot be loaded", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const get = vi.spyOn(api, "settingsGet").mockRejectedValue(new Error("db"));
    const { container } = render(<AppImageMenuEntrySwitch />);
    await waitFor(() => {
      expect(get).toHaveBeenCalled();
    });
    expect(container.textContent).toBe("");
  });
});
