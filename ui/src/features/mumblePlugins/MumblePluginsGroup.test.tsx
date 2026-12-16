import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { PhysicalPosition } from "@tauri-apps/api/dpi";
import type { DragDropEvent } from "@tauri-apps/api/webview";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createMockApi,
  setApi,
  type MockApi,
  type MumblePlugin,
  type MumblePluginFailure,
  type MumblePluginStatus,
} from "../../api";
import { applyLanguage } from "../../i18n";
import en from "../../locales/en/settings.json";
import { axeViolations } from "../../test/axe";
import { MumblePluginsGroup } from "./MumblePluginsGroup";

const nativeDrop = vi.hoisted(() => ({
  handler: null as ((event: DragDropEvent) => void) | null,
}));

vi.mock("../chat/fileDrop", async (original) => ({
  ...(await original<typeof import("../chat/fileDrop")>()),
  hasNativeFileDrop: () => true,
  onNativeFileDrop: (handler: (event: DragDropEvent) => void) => {
    nativeDrop.handler = handler;
    return () => {
      nativeDrop.handler = null;
    };
  },
}));

let api: MockApi;

async function allow(allowed: boolean) {
  await api.settingsUpdate({ ...(await api.settingsGet()), mumblePluginsAllowed: allowed });
}

/** The group with the settings record behind its switch, as the settings page wires it. */
function Harness({ initial }: { initial: boolean }) {
  const [allowed, setAllowed] = useState(initial);
  return (
    <MumblePluginsGroup
      allowed={allowed}
      onAllowedChange={(next) => {
        setAllowed(next);
        void allow(next);
      }}
    />
  );
}

async function renderGroup(allowed = true) {
  await allow(allowed);
  return render(<Harness initial={allowed} />);
}

/**
 * The install button once the plugin list has loaded. It is there, but disabled, while the list
 * loads, and a click on it then does nothing. Under load React can commit the loaded list after a
 * plain `findByRole` already returned the disabled button, so wait for it to be enabled.
 */
async function installButton() {
  const button = screen.getByRole("button", { name: "Install from file" });
  await waitFor(() => {
    expect(button).toBeEnabled();
  });
  return button;
}

const CHIP = "Native · full access";
const SANDBOXED_CHIP = "Native · sandboxed";

function pluginSwitch(name: string) {
  return screen.findByRole("switch", {
    name: (accessible) =>
      accessible === `${name} ${CHIP}` || accessible === `${name} ${SANDBOXED_CHIP}`,
  });
}

async function row(name: string) {
  const item = (await pluginSwitch(name)).closest("li");
  if (item === null) throw new Error("the switch is not inside a row");
  return within(item);
}

function installed(status: MumblePluginStatus, more: Partial<MumblePlugin> = {}): MumblePlugin {
  return {
    id: "sample",
    reportedName: "Sample",
    bundleName: null,
    reportedVersion: "1.0.0",
    bundleVersion: null,
    author: "Example Author",
    description: "Does sample things.",
    apiVersion: "1.2.0",
    fileName: "libsample.so",
    size: 2048,
    sha256: "3f9a12c4aaaabbbbccccddddeeeeffff00001111222233334444555566668b01",
    abilities: {
      audio: false,
      keyboard: false,
      positional: false,
      pluginMessages: false,
      selfReportedUpdates: false,
    },
    status,
    enabled: status === "running" || status === "starting",
    permissions: { act: false, messages: false, keyboard: false, positional: false, audio: false },
    audioConfirmed: false,
    audioTooSlow: false,
    deliveringPositions: false,
    updateUrl: null,
    sandbox: false,
    sandboxLimits: { files: "blocked", network: true, programs: true, reason: null },
    ...more,
  };
}

function setPlugins(plugins: MumblePlugin[]) {
  act(() => {
    api.mock.setMumblePlugins(plugins);
  });
}

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
  vi.spyOn(console, "error").mockImplementation(() => undefined);
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("MumblePluginsGroup", () => {
  it("starts with the switch off and the install controls disabled (AC-19.1)", async () => {
    api.mock.setMumblePlugins([]);
    await renderGroup(false);
    expect(screen.getByRole("heading", { name: /^Mumble plugins/ })).toBeInTheDocument();
    expect(
      screen.getByText(
        "Programs written for the official Mumble client. They are not sandboxed and have full access to your computer.",
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole("switch", { name: /^Allow Mumble plugins/ })).not.toBeChecked();
    expect(screen.getByText("Mumble plugins are turned off.")).toBeInTheDocument();
    expect(await screen.findByText("No Mumble plugins installed.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Install from file" })).toBeDisabled();
    expect(screen.getByText("or drop a .mumble_plugin file here")).toBeInTheDocument();
  });

  it("lists installed plugins greyed out while the switch is off", async () => {
    await renderGroup(false);
    const toggle = await pluginSwitch("AFK mover");
    expect(toggle).toBeDisabled();
    expect(toggle.closest("li")).toHaveClass("mumble-plugin--stopped");
    const crashed = await row("Radio sim");
    expect(crashed.getByRole("button", { name: "Turn on again Radio sim" })).toBeDisabled();
  });

  it("shows the general warning and leaves the switch off on Cancel (AC-19.2)", async () => {
    await renderGroup(false);
    const allowSwitch = screen.getByRole("switch", { name: /^Allow Mumble plugins/ });
    allowSwitch.focus();
    fireEvent.click(allowSwitch);
    const dialog = screen.getByRole("dialog", { name: "Mumble plugins are not sandboxed" });
    expect(dialog).toHaveTextContent(en.mumblePlugins.warning.intro);
    expect(dialog).toHaveTextContent(
      "Only install a Mumble plugin if you trust its author and got it from the author's own site.",
    );
    expect(within(dialog).getByRole("button", { name: "Cancel" })).toHaveFocus();
    expect(await axeViolations(dialog)).toEqual([]);
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(allowSwitch).not.toBeChecked();
    expect(allowSwitch).toHaveFocus();
    expect((await api.settingsGet()).mumblePluginsAllowed).toBe(false);
  });

  it("closes the warning with Escape without allowing anything", async () => {
    await renderGroup(false);
    fireEvent.click(screen.getByRole("switch", { name: /^Allow Mumble plugins/ }));
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByRole("switch", { name: /^Allow Mumble plugins/ })).not.toBeChecked();
  });

  it("enables the install controls once the warning is confirmed (AC-19.2)", async () => {
    await renderGroup(false);
    fireEvent.click(screen.getByRole("switch", { name: /^Allow Mumble plugins/ }));
    fireEvent.click(screen.getByRole("button", { name: "Allow Mumble plugins" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByRole("switch", { name: /^Allow Mumble plugins/ })).toBeChecked();
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Install from file" })).toBeEnabled();
    });
    expect(screen.queryByText("Mumble plugins are turned off.")).not.toBeInTheDocument();
    expect(await pluginSwitch("AFK mover")).toBeEnabled();
  });

  it("turns Mumble plugins off without a dialog", async () => {
    await renderGroup();
    fireEvent.click(screen.getByRole("switch", { name: /^Allow Mumble plugins/ }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByText("Mumble plugins are turned off.")).toBeInTheDocument();
    await waitFor(async () => {
      expect((await api.settingsGet()).mumblePluginsAllowed).toBe(false);
    });
  });

  it("asks for consent before installing a picked file (AC-19.3, AC-19.4)", async () => {
    api.mock.setMumblePlugins([]);
    const install = vi.spyOn(api, "mumblePluginsInstall");
    await renderGroup();
    await screen.findByText("No Mumble plugins installed.");
    const opener = screen.getByRole("button", { name: "Install from file" });
    opener.focus();
    fireEvent.click(opener);
    const dialog = await screen.findByRole("dialog", {
      name: 'Install the Mumble plugin "Squad Radio"?',
    });
    const inDialog = within(dialog);
    expect(dialog).toHaveTextContent("squad-radio.mumble_plugin");
    expect(dialog).toHaveTextContent("2.1.0");
    expect(dialog).toHaveTextContent("183.0 KB");
    expect(dialog).toHaveTextContent(en.mumblePlugins.consent.access);
    expect(dialog).toHaveTextContent(
      "It can additionally ask for: keyboard · positional data · plugin messages. These stay off until you turn them on.",
    );
    expect(inDialog.getByRole("button", { name: "Cancel" })).toHaveFocus();
    const confirm = inDialog.getByRole("button", { name: "Install" });
    expect(confirm).toBeDisabled();
    expect(await axeViolations(dialog)).toEqual([]);

    // The fingerprint is short until asked for in full.
    const short = dialog.querySelector("code")?.textContent ?? "";
    expect(short).toMatch(/^[0-9A-F]{4} [0-9A-F]{4} … [0-9A-F]{4}$/);
    fireEvent.click(inDialog.getByRole("button", { name: "Show full Fingerprint" }));
    expect(dialog.querySelector("code")?.textContent).toMatch(/^([0-9A-F]{4} ){15}[0-9A-F]{4}$/);

    fireEvent.click(inDialog.getByRole("checkbox", { name: "I trust the author of this plugin" }));
    expect(confirm).toBeEnabled();
    expect(install).not.toHaveBeenCalled();
    fireEvent.click(confirm);
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(opener).toHaveFocus();

    const toggle = await pluginSwitch("Squad Radio");
    expect(toggle).not.toBeChecked();
    expect(toggle).toBeEnabled();
    expect((await row("Squad Radio")).getByText("Off")).toBeInTheDocument();
    expect(
      screen.getByText("The Mumble plugin Squad Radio was installed. It is off."),
    ).toHaveAttribute("role", "status");
  });

  it("names no extra abilities for a plugin without any", async () => {
    vi.spyOn(api, "mumblePluginsPick").mockResolvedValue({
      token: "t",
      id: "plain",
      displayName: "libplain.so",
      fileName: "libplain.so",
      bundleVersion: null,
      size: 10,
      sha256: "ab".repeat(32),
      abilities: installed("off").abilities ?? never(),
      replaces: null,
    });
    await renderGroup();
    fireEvent.click(await installButton());
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("It can additionally ask for: none.");
    expect(within(dialog).queryByText("Version")).not.toBeInTheDocument();
  });

  it("forgets the file when the consent dialog is cancelled or closed with Escape", async () => {
    const cancel = vi.spyOn(api, "mumblePluginsCancel");
    const install = vi.spyOn(api, "mumblePluginsInstall");
    await renderGroup();
    fireEvent.click(await installButton());
    fireEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", { name: "Cancel" }),
    );
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(cancel).toHaveBeenCalledWith("mock-candidate-1");

    fireEvent.click(screen.getByRole("button", { name: "Install from file" }));
    fireEvent.keyDown(await screen.findByRole("dialog"), { key: "Escape" });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(cancel).toHaveBeenLastCalledWith("mock-candidate-2");
    expect(install).not.toHaveBeenCalled();
    expect(screen.queryByRole("switch", { name: `Squad Radio ${CHIP}` })).not.toBeInTheDocument();
  });

  it("shows a failed install inside the open dialog", async () => {
    await renderGroup();
    fireEvent.click(await installButton());
    const dialog = await screen.findByRole("dialog");
    api.mock.failNext("mumblePluginsInstall", "mumblePlugin", "io");
    fireEvent.click(within(dialog).getByRole("checkbox"));
    fireEvent.click(within(dialog).getByRole("button", { name: "Install" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      "A Mumble plugin file could not be read or written.",
    );
    expect(within(dialog).getByRole("button", { name: "Install" })).toBeEnabled();
  });

  it("does nothing when the file picker is closed without a file", async () => {
    vi.spyOn(api, "mumblePluginsPick").mockResolvedValue(null);
    await renderGroup();
    fireEvent.click(await installButton());
    await act(async () => {
      await Promise.resolve();
    });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  const STATES: [MumblePluginStatus, string, string][] = [
    ["off", "Off", "The Mumble plugin Sample is off."],
    ["starting", "Starting", "The Mumble plugin Sample is starting."],
    ["running", "Running", "The Mumble plugin Sample is running."],
    ["incompatible", "Incompatible", "The Mumble plugin Sample is incompatible"],
    ["cannotLoad", "Cannot be loaded", "The Mumble plugin Sample cannot be loaded."],
    [
      "stoppedAfterCrash",
      "Stopped after a crash",
      "The Mumble plugin Sample stopped after a crash.",
    ],
    ["notResponding", "Not responding", "The Mumble plugin Sample did not respond"],
    ["changed", "Changed since you approved it", "The file of the Mumble plugin Sample changed"],
  ];

  it.each(STATES)("shows the state %s with its own texts", async (status, text, spoken) => {
    api.mock.setMumblePlugins([installed(status)]);
    await renderGroup();
    const sample = await row("Sample");
    const toggle = sample.getByRole("switch");
    expect(sample.getByText(text)).toHaveAttribute("aria-hidden", "true");
    // The switch is described by the version and the sentence for screen readers.
    const description = document.getElementById(toggle.getAttribute("aria-describedby") ?? "");
    expect(description).toHaveTextContent("1.0.0 · ");
    expect(description).toHaveTextContent(spoken);
  });

  it("offers each state only its own actions", async () => {
    const setEnabled = vi.spyOn(api, "mumblePluginsSetEnabled");
    const actions = async (status: MumblePluginStatus) => {
      setPlugins([installed(status)]);
      const sample = await row("Sample");
      await waitFor(() => {
        expect(sample.getByText(en.mumblePlugins.status[status])).toBeInTheDocument();
      });
      return {
        sample,
        buttons: sample
          .getAllByRole("button")
          .map((button) => button.textContent)
          .filter((label) => label !== "Details"),
      };
    };
    await renderGroup();

    expect((await actions("off")).buttons).toEqual([]);
    expect((await row("Sample")).getByRole("switch")).toBeEnabled();
    expect((await actions("running")).buttons).toEqual([]);
    expect((await row("Sample")).getByRole("switch")).toBeChecked();
    expect((await actions("starting")).buttons).toEqual([]);
    expect((await row("Sample")).getByRole("switch")).toBeDisabled();
    expect((await actions("incompatible")).buttons).toEqual([]);
    expect((await row("Sample")).getByRole("switch")).toBeDisabled();
    expect((await actions("changed")).buttons).toEqual(["Review and approve"]);
    expect((await row("Sample")).getByRole("switch")).toBeDisabled();
    expect((await actions("cannotLoad")).buttons).toEqual(["Try again"]);
    expect((await row("Sample")).getByRole("switch")).toBeDisabled();
    expect((await actions("notResponding")).buttons).toEqual(["Turn on again"]);

    const { sample, buttons } = await actions("stoppedAfterCrash");
    expect(buttons).toEqual(["Turn on again"]);
    expect(sample.getByRole("switch")).toBeEnabled();
    fireEvent.click(sample.getByRole("button", { name: "Turn on again Sample" }));
    expect(setEnabled).toHaveBeenCalledWith("sample", true);
    expect(await sample.findByText("Running")).toBeInTheDocument();
  });

  it("tries a plugin that cannot be loaded again", async () => {
    api.mock.setMumblePlugins([installed("cannotLoad")]);
    const setEnabled = vi.spyOn(api, "mumblePluginsSetEnabled");
    await renderGroup();
    fireEvent.click((await row("Sample")).getByRole("button", { name: "Try again Sample" }));
    expect(setEnabled).toHaveBeenCalledWith("sample", true);
  });

  it("switches a plugin on and off", async () => {
    api.mock.setMumblePlugins([installed("off")]);
    await renderGroup();
    fireEvent.click(await pluginSwitch("Sample"));
    const sample = await row("Sample");
    expect(await sample.findByText("Running")).toBeInTheDocument();
    expect(sample.getByRole("switch")).toBeChecked();
    fireEvent.click(sample.getByRole("switch"));
    expect(await sample.findByText("Off")).toBeInTheDocument();
  });

  it("shows the details of a plugin as plain text, with its switches", async () => {
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(null);
    api.mock.setMumblePlugins([
      installed("off", {
        abilities: {
          audio: true,
          keyboard: true,
          positional: false,
          pluginMessages: false,
          selfReportedUpdates: false,
        },
      }),
    ]);
    const { container } = await renderGroup();
    const sample = await row("Sample");
    const details = sample.getByRole("button", { name: "Details Sample" });
    expect(details).toHaveAttribute("aria-expanded", "false");
    expect(sample.queryByText("by Example Author")).not.toBeInTheDocument();
    fireEvent.click(details);
    expect(details).toHaveAttribute("aria-expanded", "true");
    expect(sample.getByText("by Example Author")).toBeVisible();
    expect(sample.getByText(/Does sample things\./)).toBeVisible();
    expect(sample.getByText("3F9A 12C4 … 8B01")).toBeVisible();
    expect(sample.getByText("File libsample.so · 2.0 KB")).toBeVisible();
    // The plugin's own switch, the five permission switches ("Audio access" among them) and
    // the sandbox switch.
    expect(sample.getAllByRole("switch")).toHaveLength(7);
    expect(sample.getByRole("switch", { name: "Audio access" })).toBeEnabled();
    expect(sample.queryByText(/not supported yet/)).not.toBeInTheDocument();
    expect(sample.queryByRole("checkbox")).not.toBeInTheDocument();

    fireEvent.click(sample.getByRole("button", { name: "Copy Fingerprint" }));
    expect(copy).toHaveBeenCalledWith(
      "3F9A 12C4 AAAA BBBB CCCC DDDD EEEE FFFF 0000 1111 2222 3333 4444 5555 6666 8B01",
    );
    expect(await sample.findByText("Copied")).toBeInTheDocument();
    expect(await axeViolations(container)).toEqual([]);
  });

  it("shows a name containing HTML literally (AC-19.5)", async () => {
    const name = '<img src=x onerror="alert(1)"><b>Bold</b>';
    api.mock.setMumblePlugins([
      installed("running", {
        reportedName: name,
        author: "<i>Author</i>",
        description: '<a href="https://example.org">link</a>',
        reportedVersion: "<u>1</u>",
      }),
    ]);
    const { container } = await renderGroup();
    const sample = await row(name);
    fireEvent.click(sample.getByRole("button", { name: `Details ${name}` }));
    expect(sample.getByText(name)).toBeInTheDocument();
    expect(sample.getByText("by <i>Author</i>")).toBeInTheDocument();
    expect(sample.getByText(/<a href="https:\/\/example\.org">link<\/a>/)).toBeInTheDocument();
    expect(sample.getByText(/<u>1<\/u> ·/)).toBeInTheDocument();
    expect(container.querySelector("img, b, i, u, a")).toBeNull();
  });

  it("shows a bundle name containing HTML literally in the consent dialog", async () => {
    const name = "<b>Bundle</b>";
    vi.spyOn(api, "mumblePluginsPick").mockResolvedValue({
      token: "t",
      id: "bundle",
      displayName: name,
      fileName: "<i>file</i>.mumble_plugin",
      bundleVersion: "<u>2</u>",
      size: 10,
      sha256: "ab".repeat(32),
      abilities: installed("off").abilities ?? never(),
      replaces: null,
    });
    await renderGroup();
    fireEvent.click(await installButton());
    const dialog = await screen.findByRole("dialog", {
      name: `Install the Mumble plugin "${name}"?`,
    });
    expect(within(dialog).getByText("<i>file</i>.mumble_plugin")).toBeInTheDocument();
    expect(within(dialog).getByText("<u>2</u>")).toBeInTheDocument();
    expect(dialog.querySelector("b, i, u")).toBeNull();
  });

  it("translates every reason code and never shows the code alone", async () => {
    const codes = Object.keys(en.mumblePlugins.error) as MumblePluginFailure[];
    expect(codes).toHaveLength(20);
    api.mock.setMumblePlugins([installed("off")]);
    await renderGroup();
    const toggle = await pluginSwitch("Sample");
    for (const code of codes) {
      api.mock.failNext("mumblePluginsSetEnabled", "mumblePlugin", code);
      fireEvent.click(toggle);
      const alert = await screen.findByRole("alert");
      await waitFor(() => {
        expect(alert).toHaveTextContent(en.mumblePlugins.error[code]);
      });
      expect(alert.textContent).not.toBe(code);
    }
  });

  it("reports a failure of an unknown kind with the general text", async () => {
    api.mock.setMumblePlugins([installed("off")]);
    await renderGroup();
    api.mock.failNext("mumblePluginsRemove", "internal", "database is locked");
    const sample = await row("Sample");
    fireEvent.click(sample.getByRole("button", { name: "Details Sample" }));
    fireEvent.click(sample.getByRole("button", { name: "Remove Sample" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Something went wrong with the Mumble plugins. Try again.",
    );
    expect(screen.queryByText(/database is locked/)).not.toBeInTheDocument();
  });

  it("says so when the list cannot be loaded", async () => {
    api.mock.failNext("mumblePluginsList", "internal");
    await renderGroup();
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The Mumble plugins could not be listed.",
    );
    expect(screen.getByRole("button", { name: "Install from file" })).toBeDisabled();
  });

  it("removes a plugin", async () => {
    const remove = vi.spyOn(api, "mumblePluginsRemove");
    await renderGroup();
    const radio = await row("Radio sim");
    fireEvent.click(radio.getByRole("button", { name: "Details Radio sim" }));
    fireEvent.click(radio.getByRole("button", { name: "Remove Radio sim" }));
    expect(remove).toHaveBeenCalledWith("radiosim");
    await waitFor(() => {
      expect(screen.queryByRole("switch", { name: `Radio sim ${CHIP}` })).not.toBeInTheDocument();
    });
    expect(screen.getByText("The Mumble plugin Radio sim was removed.")).toBeInTheDocument();
    expect(screen.getByRole("switch", { name: `AFK mover ${CHIP}` })).toBeInTheDocument();
  });

  it("reviews and approves a changed plugin with the consent dialog", async () => {
    api.mock.setMumblePlugins([
      installed("changed", {
        enabled: true,
        abilities: null,
        bundleName: "Sample",
        bundleVersion: "1.0.0",
      }),
    ]);
    const approve = vi.spyOn(api, "mumblePluginsApproveChanged");
    await renderGroup();
    const sample = await row("Sample");
    fireEvent.click(sample.getByRole("button", { name: "Review and approve Sample" }));
    expect(approve).toHaveBeenCalledWith("sample");
    const dialog = await screen.findByRole("dialog", {
      name: 'Install the Mumble plugin "Sample"?',
    });
    expect(dialog).toHaveTextContent("Replaces version 1.0.0 (fingerprint 3F9A 12C4 … 8B01)");
    expect(within(dialog).getByRole("button", { name: "Install" })).toBeDisabled();
    fireEvent.click(within(dialog).getByRole("checkbox", { name: en.mumblePlugins.consent.trust }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Install" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
    expect(await (await row("Sample")).findByText("Off")).toBeInTheDocument();
  });

  it("follows changes the engine reports and announces them politely", async () => {
    api.mock.setMumblePlugins([installed("running")]);
    await renderGroup();
    const sample = await row("Sample");
    expect(sample.getByText("Running")).toBeInTheDocument();
    setPlugins([installed("stoppedAfterCrash")]);
    expect(await sample.findByText("Stopped after a crash")).toBeInTheDocument();
    expect(sample.getByRole("switch")).not.toBeChecked();
    const announcement = screen
      .getAllByRole("status")
      .find((region) => region.textContent.includes("stopped after a crash"));
    expect(announcement).toHaveTextContent(
      "The Mumble plugin Sample stopped after a crash. It stays off until you turn it on again.",
    );
    expect(announcement).toHaveClass("visually-hidden");
  });

  it("turns the permission switches on and off, all off after install (section 3)", async () => {
    api.mock.setMumblePlugins([installed("running")]);
    const setPermission = vi.spyOn(api, "mumblePluginsSetPermission");
    await renderGroup();
    const sample = await row("Sample");
    fireEvent.click(sample.getByRole("button", { name: "Details Sample" }));
    const act = sample.getByRole("switch", { name: "Act for me" });
    const messages = sample.getByRole("switch", { name: "Plugin messages" });
    const positional = sample.getByRole("switch", { name: "Positional data" });
    for (const toggle of [act, messages, positional]) expect(toggle).not.toBeChecked();
    expect(sample.getByText(en.mumblePlugins.permissions.honest)).toBeVisible();
    fireEvent.click(act);
    expect(setPermission).toHaveBeenCalledWith("sample", "act", true);
    await waitFor(() => {
      expect(sample.getByRole("switch", { name: "Act for me" })).toBeChecked();
    });
    fireEvent.click(sample.getByRole("switch", { name: "Act for me" }));
    expect(setPermission).toHaveBeenLastCalledWith("sample", "act", false);
    expect(
      sample.getByText(new RegExp(en.mumblePlugins.permissions.positionalNote.slice(0, 30))),
    ).toBeVisible();
  });

  it("switches the sandbox on and off and says what it blocks (#981)", async () => {
    api.mock.setMumblePlugins([installed("running")]);
    const setSandbox = vi.spyOn(api, "mumblePluginsSetSandbox");
    const { container } = await renderGroup();
    const sample = await row("Sample");
    expect(sample.getByText("Native · full access")).toBeVisible();
    fireEvent.click(sample.getByRole("button", { name: "Details Sample" }));
    const sandbox = () => sample.getByRole("switch", { name: "Run in a sandbox" });
    // Off by default, and the row says what that means.
    expect(sandbox()).not.toBeChecked();
    expect(sandbox()).toHaveAccessibleDescription(
      `${en.mumblePlugins.sandbox.hint} ${en.mumblePlugins.sandbox.off}`,
    );
    fireEvent.click(sandbox());
    expect(setSandbox).toHaveBeenCalledWith("sample", true);
    await waitFor(() => {
      expect(sandbox()).toBeChecked();
    });
    expect(sample.getByText("Native · sandboxed")).toBeVisible();
    const items = en.mumblePlugins.sandbox.item;
    const blocked = sample.getByRole("list");
    expect(
      within(blocked)
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    ).toEqual([items.filesBlocked, items.network, items.programs]);
    expect(sample.queryByText(en.mumblePlugins.sandbox.allows)).toBeNull();
    expect(await axeViolations(container)).toEqual([]);
    fireEvent.click(sandbox());
    expect(setSandbox).toHaveBeenLastCalledWith("sample", false);
  });

  it("lists what the sandbox leaves open and why (#981)", async () => {
    api.mock.setMumblePlugins([
      installed("running", {
        sandbox: true,
        sandboxLimits: {
          files: "changesBlocked",
          network: false,
          programs: true,
          reason: "gameMemory",
        },
      }),
    ]);
    await renderGroup();
    const sample = await row("Sample");
    fireEvent.click(sample.getByRole("button", { name: "Details Sample" }));
    const items = en.mumblePlugins.sandbox.item;
    const lists = sample.getAllByRole("list").map((list) =>
      within(list)
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    );
    expect(sample.getByText(en.mumblePlugins.sandbox.blocks)).toBeVisible();
    expect(sample.getByText(en.mumblePlugins.sandbox.allows)).toBeVisible();
    expect(lists).toEqual([
      [items.filesChangesBlocked, items.programs],
      [items.filesRead, items.network],
    ]);
    expect(sample.getByText(en.mumblePlugins.sandbox.reason.gameMemory)).toBeVisible();
  });

  it("tells that the sandbox may have stopped a failed plugin (#981)", async () => {
    api.mock.setMumblePlugins([
      installed("stoppedAfterCrash", { sandbox: true, enabled: false }),
      installed("cannotLoad", { id: "other", reportedName: "Other", sandbox: false }),
    ]);
    await renderGroup();
    const sample = await row("Sample");
    expect(sample.getByText(en.mumblePlugins.sandbox.problem)).toBeVisible();
    expect(sample.getByRole("switch", { name: /Sample/ })).toHaveAccessibleDescription(
      expect.stringContaining(en.mumblePlugins.sandbox.problem) as string,
    );
    const other = await row("Other");
    expect(other.queryByText(en.mumblePlugins.sandbox.problem)).toBeNull();
  });

  it("asks once before audio access is turned on (FR-19.51e)", async () => {
    api.mock.setMumblePlugins([installed("running")]);
    const setPermission = vi.spyOn(api, "mumblePluginsSetPermission");
    const { container } = await renderGroup();
    const sample = await row("Sample");
    fireEvent.click(sample.getByRole("button", { name: "Details Sample" }));
    const audio = () => sample.getByRole("switch", { name: "Audio access" });
    expect(audio()).not.toBeChecked();

    fireEvent.click(audio());
    let dialog = await screen.findByRole("dialog", { name: "Turn on audio access for Sample?" });
    expect(dialog).toHaveTextContent(en.mumblePlugins.audioConfirm.text);
    expect(within(dialog).getByRole("button", { name: "Cancel" })).toHaveFocus();
    expect(await axeViolations(container.ownerDocument.body)).toEqual([]);
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(setPermission).not.toHaveBeenCalled();
    expect(audio()).not.toBeChecked();

    fireEvent.click(audio());
    dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Turn on audio access" }));
    expect(setPermission).toHaveBeenCalledWith("sample", "audio", true);
    await waitFor(() => {
      expect(audio()).toBeChecked();
    });

    // Confirmed once: off and on again without asking.
    fireEvent.click(audio());
    expect(setPermission).toHaveBeenLastCalledWith("sample", "audio", false);
    await waitFor(() => {
      expect(audio()).not.toBeChecked();
    });
    fireEvent.click(audio());
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(setPermission).toHaveBeenLastCalledWith("sample", "audio", true);
  });

  it("shows and announces audio access that Mumcord turned off (FR-19.51b)", async () => {
    api.mock.setMumblePlugins([installed("running", { audioConfirmed: true })]);
    const setPermission = vi.spyOn(api, "mumblePluginsSetPermission");
    await renderGroup();
    const sample = await row("Sample");
    setPlugins([installed("running", { audioConfirmed: true, audioTooSlow: true })]);
    expect(await sample.findByText("Running · audio access turned off")).toBeInTheDocument();
    const announcement = screen
      .getAllByRole("status")
      .find((region) => region.textContent.includes("too slow"));
    expect(announcement).toHaveTextContent(
      en.mumblePlugins.statusLong.audioTooSlow.replace("{{name}}", "Sample"),
    );
    fireEvent.click(sample.getByRole("button", { name: "Details Sample" }));
    expect(sample.getByText(en.mumblePlugins.permissions.audioTooSlow)).toBeVisible();

    fireEvent.click(sample.getByRole("button", { name: "Turn audio access on again Sample" }));
    expect(setPermission).toHaveBeenLastCalledWith("sample", "audio", true);
    await waitFor(() => {
      expect(sample.getByText("Running")).toBeInTheDocument();
    });
  });

  it("offers the keyboard switch with the text field rule in its hint (FR-19.108)", async () => {
    api.mock.setMumblePlugins([
      installed("running", {
        permissions: {
          act: false,
          messages: false,
          keyboard: true,
          positional: false,
          audio: false,
        },
      }),
    ]);
    await renderGroup();
    const sample = await row("Sample");
    fireEvent.click(sample.getByRole("button", { name: "Details Sample" }));
    const keyboard = sample.getByRole("switch", { name: "Keyboard" });
    expect(keyboard).toBeEnabled();
    expect(keyboard).toBeChecked();
    expect(keyboard).toHaveAccessibleDescription(
      "Be told about keys you press while the Mumcord window is in front. Never while you type in a Mumcord text field.",
    );
  });

  it("shows a plugin that delivers positions (FR-19.49)", async () => {
    api.mock.setMumblePlugins([installed("running", { deliveringPositions: true })]);
    await renderGroup();
    const sample = await row("Sample");
    expect(sample.getByText("Running · delivering positions")).toBeInTheDocument();
  });

  it("shows a reported update address as plain text with Copy (AC-19.29)", async () => {
    const copy = vi.spyOn(api, "copyText").mockResolvedValue(null);
    const url = "https://example.org/<b>update</b>";
    api.mock.setMumblePlugins([installed("running", { updateUrl: url })]);
    const { container } = await renderGroup();
    const sample = await row("Sample");
    expect(sample.getByText("The plugin says an update is available")).toBeInTheDocument();
    expect(sample.getByText(url)).toBeInTheDocument();
    expect(container.querySelector("a")).toBeNull();
    fireEvent.click(sample.getByRole("button", { name: "Copy address" }));
    expect(copy).toHaveBeenCalledWith(url);
    expect(await sample.findByText("Copied")).toBeInTheDocument();
    expect(await axeViolations(container)).toEqual([]);
  });

  it("keeps the switches of an updated plugin only when asked to (AC-19.30)", async () => {
    api.mock.setMumblePlugins([
      installed("changed", {
        abilities: null,
        bundleName: "Sample",
        bundleVersion: "1.0.0",
      }),
    ]);
    const install = vi.spyOn(api, "mumblePluginsInstall");
    await renderGroup();
    fireEvent.click(
      (await row("Sample")).getByRole("button", { name: "Review and approve Sample" }),
    );
    const dialog = await screen.findByRole("dialog");
    const keep = within(dialog).getByRole("checkbox", {
      name: en.mumblePlugins.consent.keepSettings,
    });
    expect(keep).not.toBeChecked();
    fireEvent.click(keep);
    fireEvent.click(within(dialog).getByRole("checkbox", { name: en.mumblePlugins.consent.trust }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Install" }));
    await waitFor(() => {
      expect(install).toHaveBeenCalledWith(expect.any(String), true);
    });
  });

  it("asks a fresh install nothing about keeping switches", async () => {
    const install = vi.spyOn(api, "mumblePluginsInstall");
    await renderGroup();
    fireEvent.click(await installButton());
    const dialog = await screen.findByRole("dialog");
    expect(
      within(dialog).queryByRole("checkbox", { name: en.mumblePlugins.consent.keepSettings }),
    ).not.toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("checkbox"));
    fireEvent.click(within(dialog).getByRole("button", { name: "Install" }));
    await waitFor(() => {
      expect(install).toHaveBeenCalledWith(expect.any(String), false);
    });
  });

  it("explains a run started with --no-mumble-plugins", async () => {
    await renderGroup();
    await pluginSwitch("AFK mover");
    act(() => {
      api.mock.setMumblePluginsDisabledForRun(true);
    });
    expect(
      await screen.findByText(
        "Mumcord was started with --no-mumble-plugins. No Mumble plugin is started in this run, and none can be installed or turned on.",
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Install from file" })).toBeDisabled();
    expect(await pluginSwitch("AFK mover")).toBeDisabled();
    expect((await row("AFK mover")).getByText("Off")).toBeInTheDocument();
    expect(screen.queryByText("Mumble plugins are turned off.")).not.toBeInTheDocument();
  });

  describe("dropping a file", () => {
    const inside = new PhysicalPosition(50, 50);

    function drag(event: DragDropEvent) {
      act(() => {
        nativeDrop.handler?.(event);
      });
    }

    beforeEach(() => {
      vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
        new DOMRect(0, 0, 400, 300),
      );
    });

    it("highlights and announces the drop zone, then asks for consent", async () => {
      const inspect = vi.spyOn(api, "mumblePluginsInspect");
      const { container } = await renderGroup();
      await pluginSwitch("AFK mover");
      const zone = container.querySelector(".mumble-plugins");
      drag({ type: "enter", paths: ["/home/zoe/TeamTalk.mumble_plugin"], position: inside });
      expect(zone).toHaveClass("mumble-plugins--drag");
      expect(
        screen.getByText("Drop the file here to install it as a Mumble plugin."),
      ).toHaveAttribute("role", "status");
      drag({ type: "leave" });
      expect(zone).not.toHaveClass("mumble-plugins--drag");

      drag({ type: "over", position: inside });
      drag({ type: "drop", paths: ["/home/zoe/TeamTalk.mumble_plugin"], position: inside });
      expect(zone).not.toHaveClass("mumble-plugins--drag");
      expect(inspect).toHaveBeenCalledWith("/home/zoe/TeamTalk.mumble_plugin");
      expect(
        await screen.findByRole("dialog", { name: 'Install the Mumble plugin "TeamTalk"?' }),
      ).toBeInTheDocument();
    });

    it("ignores a drop outside the group", async () => {
      const inspect = vi.spyOn(api, "mumblePluginsInspect");
      await renderGroup();
      await pluginSwitch("AFK mover");
      drag({
        type: "drop",
        paths: ["/home/zoe/a.mumble_plugin"],
        position: new PhysicalPosition(900, 900),
      });
      expect(inspect).not.toHaveBeenCalled();
    });

    it("ignores a drop while Mumble plugins are turned off", async () => {
      const inspect = vi.spyOn(api, "mumblePluginsInspect");
      const { container } = await renderGroup(false);
      await pluginSwitch("AFK mover");
      drag({ type: "enter", paths: ["/home/zoe/a.mumble_plugin"], position: inside });
      expect(container.querySelector(".mumble-plugins")).not.toHaveClass("mumble-plugins--drag");
      drag({ type: "drop", paths: ["/home/zoe/a.mumble_plugin"], position: inside });
      expect(inspect).not.toHaveBeenCalled();
    });

    it("ignores a drop while the group lies behind a modal layer", async () => {
      const inspect = vi.spyOn(api, "mumblePluginsInspect");
      const { container } = await renderGroup();
      await pluginSwitch("AFK mover");
      container.setAttribute("inert", "");
      drag({ type: "drop", paths: ["/home/zoe/a.mumble_plugin"], position: inside });
      expect(inspect).not.toHaveBeenCalled();
    });

    it("explains why a dropped file is refused", async () => {
      await renderGroup();
      await pluginSwitch("AFK mover");
      drag({ type: "drop", paths: ["/home/zoe/notes.txt"], position: inside });
      expect(await screen.findByRole("alert")).toHaveTextContent(
        "This file is neither a .mumble_plugin bundle nor a Mumble plugin library for this computer.",
      );
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
  });
});

function never(): never {
  throw new Error("the sample plugin has abilities");
}
