import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";
import { PreferencesProvider } from "../../../app/PreferencesProvider";
import { createMockApi, setApi, type MockApi, type Settings } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { QuickSettings } from "../../userpanel/QuickSettings";
import { useSettings } from "../useSettings";
import { SettingsNavigationContext } from "../settingsNavigation";
import { PositionalGroup } from "./PositionalGroup";
import { closePositionalViewer, isPositionalViewerOpen } from "../../positional/viewerStore";

let api: MockApi;
let settings: Settings;
let saves: MockInstance<MockApi["settingsUpdate"]>;

beforeEach(async () => {
  localStorage.clear();
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
  settings = await api.settingsGet();
  saves = vi.spyOn(api, "settingsUpdate");
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

/** The group as the settings screen mounts it: loaded and saved through the engine. */
function Screen() {
  const { settings: loaded, update } = useSettings();
  return loaded ? <PositionalGroup settings={loaded} update={update} /> : null;
}

/** The positional switch of the last settings record handed to the engine. */
function lastSaved(): boolean | undefined {
  return saves.mock.lastCall?.[0].positional.enabled;
}

const SWITCH = { name: "Positional audio Beta feature" };

describe("PositionalGroup", () => {
  it("opens the viewer from Show viewer (FR-25.26)", () => {
    render(<PositionalGroup settings={settings} update={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Show viewer" }));
    expect(isPositionalViewerOpen()).toBe(true);
    closePositionalViewer();
  });

  it("shows the toggle's key and jumps to its row in the hotkeys (FR-25.24)", () => {
    const jumpTo = vi.fn();
    render(
      <SettingsNavigationContext
        value={{
          compatibilityFocusPending: false,
          compatibilityFocused: vi.fn(),
          jumpTo,
          openCompatibilityMode: vi.fn(),
        }}
      >
        <PositionalGroup settings={settings} update={vi.fn()} />
      </SettingsNavigationContext>,
    );
    expect(screen.getByText("Toggle positional audio")).toBeVisible();
    expect(screen.getByText("Not set")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Change…" }));
    expect(jumpTo).toHaveBeenCalledWith({
      section: "voiceAudio",
      group: "sections.hotkeys",
      control: "hotkeys.action.togglePositional",
    });
  });

  it("follows a switch made elsewhere, so a later save keeps it (FR-25.20)", async () => {
    render(
      <PreferencesProvider>
        <Screen />
      </PreferencesProvider>,
    );
    const toggle = await screen.findByRole("switch", SWITCH);
    expect(toggle).not.toBeChecked();
    act(() => {
      api.mock.emit("positionalStatusChanged", {
        status: { enabled: true, source: null, game: null, senders: [] },
      });
    });
    expect(toggle).toBeChecked();
    fireEvent.change(screen.getByLabelText("Silent beyond (metres)"), { target: { value: "30" } });
    await waitFor(() => {
      expect(saves.mock.lastCall?.[0].positional).toMatchObject({ enabled: true, maxDistance: 30 });
    });
  });

  it("is off by default and turns positional audio on", () => {
    const update = vi.fn();
    render(<PositionalGroup settings={settings} update={update} />);
    const toggle = screen.getByRole("switch", SWITCH);
    expect(toggle).not.toBeChecked();
    fireEvent.click(toggle);
    expect(update).toHaveBeenCalledWith({
      positional: { enabled: true, minDistance: 1, maxDistance: 15, viewerOrientation: "facingUp" },
    });
  });

  it("saves valid distances and flags invalid ones without saving", () => {
    const update = vi.fn();
    render(<PositionalGroup settings={settings} update={update} />);
    const max = screen.getByLabelText("Silent beyond (metres)");
    fireEvent.change(max, { target: { value: "40" } });
    expect(update).toHaveBeenLastCalledWith({
      positional: {
        enabled: false,
        minDistance: 1,
        maxDistance: 40,
        viewerOrientation: "facingUp",
      },
    });
    expect(screen.queryByRole("alert")).toBeNull();

    update.mockClear();
    fireEvent.change(max, { target: { value: "1" } });
    expect(update).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toHaveTextContent("Enter distances in metres");
    expect(max).toHaveAttribute("aria-invalid", "true");

    fireEvent.change(max, { target: { value: "1001" } });
    expect(update).not.toHaveBeenCalled();
    fireEvent.change(max, { target: { value: "" } });
    expect(update).not.toHaveBeenCalled();
    fireEvent.change(screen.getByLabelText("Full volume up to (metres)"), {
      target: { value: "-1" },
    });
    expect(update).not.toHaveBeenCalled();
  });

  it("says no game is detected while no source delivers positions", async () => {
    render(<PositionalGroup settings={settings} update={vi.fn()} />);
    expect(await screen.findByText("No game detected")).toBeInTheDocument();
  });

  it("shows the source and game, and follows status changes", async () => {
    vi.spyOn(api, "positionalStatus").mockResolvedValue({
      enabled: true,
      source: "Mumble Link",
      game: "Factorio",
      senders: [],
    });
    render(<PositionalGroup settings={settings} update={vi.fn()} />);
    expect(await screen.findByText("Positions from: Mumble Link – Factorio")).toBeInTheDocument();

    act(() => {
      api.mock.emit("positionalStatusChanged", {
        status: { enabled: true, source: "Plugin X", game: null, senders: [] },
      });
    });
    expect(screen.getByText("Positions from: Plugin X")).toBeInTheDocument();

    act(() => {
      api.mock.emit("positionalStatusChanged", {
        status: { enabled: true, source: null, game: null, senders: [] },
      });
    });
    expect(screen.getByText("No game detected")).toBeInTheDocument();
  });

  it("marks the group as beta with a hint", () => {
    render(<PositionalGroup settings={settings} update={vi.fn()} />);
    const heading = screen.getByRole("heading", { name: /Positional audio/u });
    expect(within(heading).getByText("Beta")).toBeInTheDocument();
    expect(within(heading).getByText("Beta feature")).toBeInTheDocument();
    const head = heading.parentElement as HTMLElement;
    expect(
      within(head).getByRole("button", { name: "More information: Positional audio" }),
    ).toHaveAttribute("data-tooltip", expect.stringMatching(/depend on the game/u));
  });

  it("puts the quick settings row in the collapsed Beta group", async () => {
    render(
      <PreferencesProvider>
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
        />
      </PreferencesProvider>,
    );
    const head = await screen.findByRole("menuitem", { name: "Beta" });
    expect(screen.queryByRole("menuitemcheckbox", { name: /^Positional audio/u })).toBeNull();
    fireEvent.click(head);
    const row = screen.getByRole("menuitemcheckbox", { name: /^Positional audio/u });
    expect(within(row).queryByText("Beta")).toBeNull();
  });

  it("keeps the quick settings switch and the settings switch in step", async () => {
    const quick = render(
      <PreferencesProvider>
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
        />
      </PreferencesProvider>,
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "Beta" }));
    const quickSwitch = screen.getByRole("menuitemcheckbox", { name: /^Positional audio/u });
    expect(quickSwitch).toHaveAttribute("aria-checked", "false");
    fireEvent.click(quickSwitch);
    await waitFor(() => {
      expect(lastSaved()).toBe(true);
    });
    quick.unmount();

    // The settings screen reads the same setting and changes it back.
    render(
      <PreferencesProvider>
        <Screen />
      </PreferencesProvider>,
    );
    const toggle = await screen.findByRole("switch", SWITCH);
    await waitFor(() => {
      expect(toggle).toBeChecked();
    });
    fireEvent.click(toggle);
    await waitFor(() => {
      expect(lastSaved()).toBe(false);
    });
  });
});
