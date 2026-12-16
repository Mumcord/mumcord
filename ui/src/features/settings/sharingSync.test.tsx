import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi, type Settings } from "../../api";
import { PreferencesContext, type Preferences } from "../../app/preferences";
import { fakeView } from "../../app/testView";
import { ViewContext } from "../../app/view";
import { applyLanguage } from "../../i18n";
import { QuickSettings } from "../userpanel/QuickSettings";
import { SettingsScreen } from "./SettingsScreen";

// The quick settings Sharing group lists the same settings as the Sharing page (#1118): adding a
// switch to one without the other fails here.

type SharedKey = keyof Pick<
  Settings,
  | "nowPlaying"
  | "nowGaming"
  | "filesReceive"
  | "historySharing"
  | "linkPreviews"
  | "offerFullImages"
  | "loadFullImages"
>;

/** Each shared setting with its switch on the page and its row in the quick settings. */
const SHARED: readonly { key: SharedKey; page: string; quick: string }[] = [
  { key: "nowPlaying", page: "Share what I'm listening to", quick: "Share what I'm listening to" },
  { key: "nowGaming", page: "Share the game I'm playing", quick: "Share the game I'm playing" },
  { key: "filesReceive", page: "Receive files from other Mumcord users", quick: "Receive files" },
  { key: "historySharing", page: "Share my channel history", quick: "Share my channel history" },
  { key: "linkPreviews", page: "Show link previews and embeds", quick: "Link previews and embeds" },
  { key: "offerFullImages", page: "Offer my full-size images", quick: "Offer full-size images" },
  {
    key: "loadFullImages",
    page: "Load full-size images from others",
    quick: "Load full-size images",
  },
];

let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  setApi(undefined);
});

function withProviders(children: ReactNode) {
  const preferences: Preferences = {
    theme: "system",
    resolvedTheme: "dark",
    language: "en",
    chatDisplay: "cozy",
    linkPreviews: true,
    hideEmptyChannels: false,
    talkingFirst: false,
    showWeakConnectionIcon: true,
    lowLatency: false,
    listenDuckingPercent: 30,
    applySettings: vi.fn<Preferences["applySettings"]>(),
  };
  return (
    <PreferencesContext.Provider value={preferences}>
      <ViewContext.Provider value={fakeView()}>{children}</ViewContext.Provider>
    </PreferencesContext.Provider>
  );
}

async function openQuickSharing() {
  render(
    withProviders(
      <QuickSettings
        menu={{ x: 0, y: 0, opener: null }}
        account={{
          connected: false,
          registered: false,
          canRegister: false,
          onEditProfile: vi.fn(),
          onRegister: vi.fn(),
        }}
        onClose={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    ),
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Sharing" }));
  return screen.getByRole("group", { name: "Sharing" });
}

describe("Sharing page and quick settings Sharing group", () => {
  it("the page holds exactly the shared settings, each bound to its setting", async () => {
    render(withProviders(<SettingsScreen />));
    fireEvent.click(await screen.findByRole("tab", { name: "Sharing" }));
    const panel = await screen.findByRole("tabpanel");
    await waitFor(() => {
      expect(within(panel).getAllByRole("switch")).toHaveLength(SHARED.length);
    });
    for (const { key, page } of SHARED) {
      const before = (await api.settingsGet())[key];
      fireEvent.click(within(panel).getByRole("switch", { name: new RegExp(`^${page}`, "u") }));
      await waitFor(async () => {
        expect((await api.settingsGet())[key]).toBe(!before);
      });
    }
  });

  it("the quick settings group holds the same settings, counted, each bound to its setting", async () => {
    const group = await openQuickSharing();
    const rows = within(group).getAllByRole("menuitemcheckbox");
    expect(rows.map((row) => row.querySelector(".quick-settings__label")?.textContent)).toEqual(
      SHARED.map(({ quick }) => quick),
    );
    expect(
      screen.getByRole("menuitem", { name: "Sharing" }).querySelector(".quick-settings__count"),
    ).toHaveTextContent(String(SHARED.length));
    for (const { key, quick } of SHARED) {
      const before = (await api.settingsGet())[key];
      fireEvent.click(
        within(group).getByRole("menuitemcheckbox", { name: new RegExp(`^${quick}`, "u") }),
      );
      await waitFor(async () => {
        expect((await api.settingsGet())[key]).toBe(!before);
      });
    }
  });
});
