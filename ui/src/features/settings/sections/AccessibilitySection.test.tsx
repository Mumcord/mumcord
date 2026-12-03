import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type Settings } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { SettingsNavigationContext, type SettingsNavigation } from "../settingsNavigation";
import { AccessibilityCard } from "./AccessibilitySection";

let settings: Settings;

beforeEach(async () => {
  await applyLanguage("en");
  const api = createMockApi();
  setApi(api);
  settings = await api.settingsGet();
});

describe("AccessibilityCard", () => {
  it("points to the read-aloud card instead of repeating it (spec 22 section 5.1)", () => {
    const jumpTo = vi.fn();
    const navigation = { jumpTo } as unknown as SettingsNavigation;
    render(
      <SettingsNavigationContext.Provider value={navigation}>
        <AccessibilityCard settings={settings} update={vi.fn()} />
      </SettingsNavigationContext.Provider>,
    );
    expect(
      screen.getByText("Read aloud — Mumcord can read messages and events with a system voice."),
    ).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Open Read aloud settings" }));
    expect(jumpTo).toHaveBeenCalledWith({
      section: "chatNotifications",
      group: "readAloud.title",
      control: "readAloud.switch",
    });
  });
});
