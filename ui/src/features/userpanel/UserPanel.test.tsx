import { closePositionalViewer, isPositionalViewerOpen } from "../positional/viewerStore";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PreferencesProvider } from "../../app/PreferencesProvider";
import { ViewContext, type View } from "../../app/view";
import { createMockApi, setApi, type MockApi, type Settings } from "../../api";
import { subscribeAnnouncements } from "../../a11y/announcer";
import "../../i18n";
import { axeViolations } from "../../test/axe";
import { getShownServerId, resetServerStore, showServer } from "../channels/serverStore";
import { resetNowGamingStore } from "../nowgaming";
import { resetReadAloudStore } from "../readAloud/readAloudStore";
import { refreshIdentities, setServerIdentity } from "../servers";
import { resetNowPlayingStore } from "../nowplaying";
import { setSettingsOpener } from "../settings/settingsOpener";
import { addServer } from "../servers/store";
import { UserPanel } from "./UserPanel";
import { LEVEL_FRAME_MS } from "./useMicLevelFill";

const files = vi.hoisted(() => ({
  pickImagePath: vi.fn<() => Promise<string | null>>(),
  pickSavePath: vi.fn<() => Promise<string | null>>(),
}));
vi.mock("./files", () => files);

const openSettings = vi.fn();
const view: View = {
  screen: "main",
  overlay: null,
  finishWizard: vi.fn(),
  openSettings,
  closeOverlay: vi.fn(),
} as unknown as View;

let api: MockApi;
let announcements: string[];
let stopAnnouncements: () => void;

async function setup(connect = true, registered = false, talk?: Partial<Settings>) {
  api = createMockApi({ seed: "ready" });
  setApi(api);
  if (talk) await api.settingsUpdate({ ...(await api.settingsGet()), ...talk });
  resetServerStore();
  if (connect) {
    const [server] = await api.serversList();
    await api.connect((server ?? { id: 0 }).id, null, null);
  }
  render(
    <PreferencesProvider>
      <ViewContext.Provider value={view}>
        {/* The app mounts the panel in a labelled section (AppShell); axe's region rule needs it. */}
        <section aria-label="User panel">
          <UserPanel />
        </section>
      </ViewContext.Provider>
    </PreferencesProvider>,
  );
  if (connect) {
    await screen.findByRole("button", { name: "Mute microphone" });
    const snapshot = await api.sessionSnapshot(1);
    const self = snapshot?.users.find((u) => u.session === snapshot.selfSession);
    if (self)
      act(() => {
        api.mock.emit("userUpserted", { serverId: 1, user: { ...self, registered } });
      });
  }
}

beforeEach(() => {
  // jsdom has no modal dialogs.
  Object.assign(HTMLDialogElement.prototype, {
    showModal(this: HTMLDialogElement) {
      this.setAttribute("open", "");
    },
    close(this: HTMLDialogElement) {
      this.removeAttribute("open");
    },
  });
  announcements = [];
  stopAnnouncements = subscribeAnnouncements((a) => announcements.push(a.message));
  files.pickImagePath.mockReset();
  files.pickSavePath.mockReset();
});

afterEach(() => {
  stopAnnouncements();
  setApi(undefined);
  resetServerStore();
  resetNowPlayingStore();
  resetNowGamingStore();
  resetReadAloudStore();
});

const mute = () => screen.getByRole("button", { name: "Mute microphone" });
const deafen = () => screen.getByRole("button", { name: "Deafen" });
const READ_ONLY = /^Read-only$/;

/** Leaves the read-only start of a fresh connect through the notice's join button. */
async function joinVoice() {
  fireEvent.click(await screen.findByRole("button", { name: /^Join / }));
  await waitFor(() => {
    expect(screen.queryByText(READ_ONLY)).not.toBeInTheDocument();
  });
}

/** Disconnects and connects again: a fresh, user-initiated connect. */
async function freshConnect() {
  const [server] = await api.serversList();
  await act(() => api.disconnect(1));
  await act(() => api.connect((server ?? { id: 0 }).id, null, null));
  await screen.findByRole("button", { name: "Mute microphone" });
}

async function openMenuItem(name: string) {
  fireEvent.click(screen.getByRole("button", { name: "Quick settings" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: new RegExp(`^${name}`, "u") }));
}

describe("UserPanel", () => {
  it("offers a named disconnect button only while connected and calls disconnect", async () => {
    await setup();
    const button = await screen.findByRole("button", { name: /^Disconnect from / });
    expect(button).toHaveAttribute("data-tooltip", button.getAttribute("aria-label"));
    const spy = vi.spyOn(api, "disconnect");
    fireEvent.click(button);
    await waitFor(() => {
      expect(spy).toHaveBeenCalled();
    });
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: /^Disconnect from / })).not.toBeInTheDocument();
    });
  });

  it("hides the disconnect button while disconnected", async () => {
    await setup(false);
    expect(screen.queryByRole("button", { name: /^Disconnect from / })).not.toBeInTheDocument();
  });

  it("shows a notice when the default avatar was too large for the server", async () => {
    await setup();
    act(() => {
      api.mock.emit("defaultAvatarSkipped", { serverId: 1 });
    });
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Your default avatar was not sent: it is too large for this server.",
    );
  });

  it("toggles mute and reflects it", async () => {
    await setup();
    await joinVoice();
    expect(mute()).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(mute());
    await waitFor(() => {
      expect(mute()).toHaveAttribute("aria-pressed", "true");
    });
    expect(announcements).toContain("Microphone muted");
  });

  it("deafen implies mute and undeafen restores it", async () => {
    await setup();
    await joinVoice();
    fireEvent.click(deafen());
    await waitFor(() => {
      expect(deafen()).toHaveAttribute("aria-pressed", "true");
    });
    expect(mute()).toHaveAttribute("aria-pressed", "true");
    expect(announcements.join("|")).toContain("Deafened");
    fireEvent.click(deafen());
    await waitFor(() => {
      expect(deafen()).toHaveAttribute("aria-pressed", "false");
    });
    expect(mute()).toHaveAttribute("aria-pressed", "false");
  });

  it("unmuting while deafened undeafens", async () => {
    await setup();
    await joinVoice();
    fireEvent.click(deafen());
    await waitFor(() => {
      expect(deafen()).toHaveAttribute("aria-pressed", "true");
    });
    fireEvent.click(mute());
    await waitFor(() => {
      expect(deafen()).toHaveAttribute("aria-pressed", "false");
    });
    expect(mute()).toHaveAttribute("aria-pressed", "false");
  });

  it("starts read-only after a fresh connect; the notice's join button turns voice on", async () => {
    await setup();
    expect(screen.getByText(READ_ONLY)).toBeInTheDocument();
    expect(mute()).toHaveAttribute("aria-pressed", "true");
    expect(deafen()).toHaveAttribute("aria-pressed", "true");
    const spy = vi.spyOn(api, "channelJoin");
    const snapshot = await api.sessionSnapshot(1);
    const self = snapshot?.users.find((u) => u.session === snapshot.selfSession);
    await joinVoice();
    expect(spy).toHaveBeenCalledWith(1, self?.channelId);
    expect(mute()).toHaveAttribute("aria-pressed", "false");
    expect(deafen()).toHaveAttribute("aria-pressed", "false");
  });

  it("a join after a fresh connect restores the last own mute choice (QA.7)", async () => {
    await setup();
    await joinVoice();
    fireEvent.click(mute());
    await waitFor(() => {
      expect(mute()).toHaveAttribute("aria-pressed", "true");
    });
    await freshConnect();
    expect(await screen.findByText(READ_ONLY)).toBeInTheDocument();
    await joinVoice();
    expect(mute()).toHaveAttribute("aria-pressed", "true");
    expect(deafen()).toHaveAttribute("aria-pressed", "false");
  });

  it("a join restoring a deafened choice still ends read-only", async () => {
    await setup();
    await joinVoice();
    fireEvent.click(deafen());
    await waitFor(() => {
      expect(deafen()).toHaveAttribute("aria-pressed", "true");
    });
    await freshConnect();
    expect(await screen.findByText(READ_ONLY)).toBeInTheDocument();
    await joinVoice();
    expect(deafen()).toHaveAttribute("aria-pressed", "true");
    expect(mute()).toHaveAttribute("aria-pressed", "true");
  });

  it("undeafening ends read-only; a deliberate deafen later shows no notice", async () => {
    await setup();
    fireEvent.click(deafen());
    await waitFor(() => {
      expect(screen.queryByText(READ_ONLY)).not.toBeInTheDocument();
    });
    fireEvent.click(deafen());
    await waitFor(() => {
      expect(deafen()).toHaveAttribute("aria-pressed", "true");
    });
    expect(screen.queryByText(READ_ONLY)).not.toBeInTheDocument();
  });

  it("shows the voice location after a join; clicking it shows the voice server (FR-2.5)", async () => {
    await setup();
    expect(screen.queryByText(/^Voice: /)).not.toBeInTheDocument();
    await joinVoice();
    // Voice on the shown server: the strip shows the channel (the server is the subtitle), screen
    // readers get the whole location.
    expect(await screen.findByText(/^Voice: .+ · Local test server$/)).toHaveClass(
      "visually-hidden",
    );
    expect(screen.queryByRole("button", { name: /^Voice: / })).not.toBeInTheDocument();

    const second = await api.serverAdd({
      label: "Second",
      address: "two.example.org",
      port: 64738,
      username: "You",
      password: { kind: "keep" },
    });
    await act(() => api.connect(second.id, null, null));
    act(() => {
      showServer(second.id);
    });
    // Second is read-only, but voice (and the mute buttons) stay on the first server.
    const line = screen.getByRole("button", {
      name: /^Voice: .+ · Local test server – show this server$/,
    });
    expect(line.textContent).toMatch(/^Voice: .+ · Local test server$/);
    expect(screen.queryByText(READ_ONLY)).not.toBeInTheDocument();
    expect(deafen()).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(screen.getByRole("button", { name: /^Voice: / }));
    expect(getShownServerId()).toBe(1);
    // The panel's Disconnect acts on the shown server only (FR-2.9).
    act(() => {
      showServer(second.id);
    });
    const spy = vi.spyOn(api, "disconnect");
    fireEvent.click(screen.getByRole("button", { name: /^Disconnect from/ }));
    await waitFor(() => {
      expect(spy).toHaveBeenCalledWith(second.id);
    });
  });

  it("an automatic reconnect keeps the read-only state as it was", async () => {
    await setup();
    act(() => {
      api.mock.loseConnection();
      api.mock.completeReconnect();
    });
    expect(screen.getByText(READ_ONLY)).toBeInTheDocument();
    await joinVoice();
    fireEvent.click(deafen());
    await waitFor(() => {
      expect(deafen()).toHaveAttribute("aria-pressed", "true");
    });
    act(() => {
      api.mock.loseConnection();
      api.mock.completeReconnect();
    });
    expect(screen.queryByText(READ_ONLY)).not.toBeInTheDocument();
  });

  it("offers connection info only while connected", async () => {
    await setup();
    fireEvent.click(screen.getByRole("button", { name: "Connection info" }));
    expect(await screen.findByRole("dialog", { name: "Connection info" })).toBeInTheDocument();
  });

  it("hides connection info when not connected", async () => {
    await setup(false);
    expect(screen.queryByRole("button", { name: "Connection info" })).not.toBeInTheDocument();
  });

  it("opens the quick settings on a left click, not the full settings", async () => {
    await setup();
    fireEvent.click(screen.getByRole("button", { name: "Quick settings" }));
    expect(await screen.findByRole("menu", { name: "Quick settings" })).toBeInTheDocument();
    expect(openSettings).not.toHaveBeenCalled();
  });

  it("disables toggles when not connected", async () => {
    await setup(false);
    expect(mute()).toBeDisabled();
    expect(deafen()).toBeDisabled();
  });

  it("shows the certificate name of the identity the shown server uses", async () => {
    await setup(false);
    await api.identityCreate("Zoe (Acme)", "Work");
    await refreshIdentities();
    const [server] = await api.serversList();
    const id = (server ?? { id: 0 }).id;
    showServer(id);
    await setServerIdentity(id, 2, false);
    await waitFor(() => {
      expect(screen.getByText("Zoe (Acme)")).toBeInTheDocument();
    });
  });

  it("registers after explaining and exporting the identity, then hides the menu item", async () => {
    await setup();
    await api.identityCreate("Self", null);
    const exportSpy = vi.spyOn(api, "identityExport");
    files.pickSavePath.mockResolvedValue("/tmp/id.p12");
    await openMenuItem("Register on this server");
    const dialog = await screen.findByRole("dialog", { name: "Register on this server" });
    expect(dialog).toHaveTextContent(/back up|backup/i);
    fireEvent.click(screen.getByRole("button", { name: "Export identity" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Enter a password");
    fireEvent.change(screen.getByLabelText("Password for the backup file"), {
      target: { value: "pw" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Export identity" }));
    await waitFor(() => {
      expect(exportSpy).toHaveBeenCalledWith(1, "/tmp/id.p12", "pw");
    });
    fireEvent.click(screen.getByRole("button", { name: "Register" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
    fireEvent.click(screen.getByRole("button", { name: "Quick settings" }));
    await screen.findByRole("menuitem", { name: /^Edit profile/u });
    expect(screen.queryByRole("menuitem", { name: /^Register on this server/u })).toBeNull();
  });

  it("shows a plain error when registering is refused", async () => {
    await setup();
    await openMenuItem("Register on this server");
    api.mock.failNext("registerSelf", "permissionDenied", "No way");
    fireEvent.click(await screen.findByRole("button", { name: "Register" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("No way");
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });

  async function editable(): Promise<HTMLElement> {
    const field = await screen.findByRole("textbox", { name: "About you" });
    await waitFor(() => {
      expect(field).toHaveAttribute("contenteditable", "true");
    });
    return field;
  }

  function typeHtml(field: HTMLElement, html: string) {
    field.innerHTML = html;
    fireEvent.input(field);
  }

  it("keeps formatting and drops active content when editing a comment", async () => {
    await setup();
    const comment = vi.spyOn(api, "setOwnComment");
    vi.spyOn(api, "personProfile").mockResolvedValue({
      ...(await api.personProfile(1, 1)),
      comment: '<p><b>hi</b> <u>there</u><script>x()</script><img src="http://evil/x.png"></p>',
    });
    await openMenuItem("Edit profile");
    const field = await editable();
    await waitFor(() => {
      expect(field.innerHTML).toContain("<b>hi</b>");
    });
    expect(field.innerHTML).toContain("<u>there</u>");
    expect(field.innerHTML).not.toMatch(/script|img/u);
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
    expect(comment).not.toHaveBeenCalled();
  });

  it("sends only visible comments and offers the formatting toolbar", async () => {
    await setup();
    const comment = vi.spyOn(api, "setOwnComment");
    await openMenuItem("Edit profile");
    const toolbar = await screen.findByRole("toolbar", { name: "Formatting" });
    for (const name of [
      "Bold",
      "Italic",
      "Underline",
      "Strikethrough",
      "Text colour",
      "Link",
      "Insert image",
      "Bulleted list",
      "Numbered list",
    ]) {
      expect(within(toolbar).getByRole("button", { name })).toBeInTheDocument();
    }
    typeHtml(await editable(), "<b>x</b><onerror>");
    typeHtml(await editable(), "<br> <b></b>");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(comment).toHaveBeenCalledWith(1, "");
    });
  });

  it("disables Save with the reason when the comment is too long for the server", async () => {
    await setup();
    const comment = vi.spyOn(api, "setOwnComment");
    await openMenuItem("Edit profile");
    typeHtml(await editable(), `<p>${"x".repeat(5001)}</p>`);
    const save = screen.getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();
    expect(
      screen.getByText("Can't save: your comment is too long for this server"),
    ).toBeInTheDocument();
    fireEvent.submit(save);
    expect(comment).not.toHaveBeenCalled();
  });

  it("saves avatar and comment", async () => {
    await setup();
    const avatar = vi.spyOn(api, "setOwnAvatar");
    const comment = vi.spyOn(api, "setOwnComment");
    files.pickImagePath.mockResolvedValue("/home/me/face.png");
    await openMenuItem("Edit profile");
    fireEvent.click(await screen.findByRole("button", { name: "Choose picture" }));
    await screen.findByText("Selected: face.png");
    const text = await editable();
    typeHtml(text, "a &lt; b<br>line");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
    expect(avatar).toHaveBeenCalledWith(1, "/home/me/face.png");
    expect(comment).toHaveBeenCalledWith(1, "a &lt; b<br />line");
  });

  it("explains the avatar re-send only to unregistered users", async () => {
    const hint = /keeps avatars only for registered users/;
    await setup();
    await openMenuItem("Edit profile");
    expect(await screen.findByRole("dialog")).toHaveTextContent(hint);
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await act(async () => {
      await api.registerSelf(1);
    });
    await openMenuItem("Edit profile");
    expect(await screen.findByRole("dialog")).not.toHaveTextContent(hint);
  });

  it("shows the size limit error and keeps the dialog open", async () => {
    await setup();
    await openMenuItem("Edit profile");
    typeHtml(await editable(), "x");
    api.mock.failNext("setOwnComment", "messageTooLarge");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("too large for the server");
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });

  it("shows the own avatar when the server has one and refreshes on a hash change", async () => {
    await setup();
    const userButton = () => {
      const el = document.querySelector<HTMLElement>(".userpanel__profile");
      if (!el) throw new Error("user name area missing");
      return el;
    };
    expect(userButton().querySelector("img")).toBeNull();
    expect(userButton().querySelector(".userpanel-avatar")).toHaveAttribute("data-initial");
    const personProfile = vi.spyOn(api, "personProfile");
    await act(async () => {
      await api.setOwnAvatar(1, "/a.png");
    });
    await waitFor(() => {
      expect(userButton().querySelector("img")).not.toBeNull();
    });
    expect(personProfile).toHaveBeenCalledTimes(1);
    await act(async () => {
      await api.setOwnAvatar(1, "/b.png");
    });
    await waitFor(() => {
      expect(personProfile).toHaveBeenCalledTimes(2);
    });
    await act(async () => {
      await api.setOwnAvatar(1, null);
    });
    await waitFor(() => {
      expect(userButton().querySelector("img")).toBeNull();
    });
  });

  it("shows the name with a status line in the top row and the buttons below", async () => {
    await setup();
    const name = document.querySelector<HTMLElement>(".userpanel__name");
    if (!name) throw new Error("name missing");
    expect(name).toHaveAttribute("data-tooltip", name.textContent);
    const profile = document.querySelector<HTMLElement>(".userpanel__profile");
    // Plain text, not a control: the name area offers no button or menu (edits live in quick settings).
    expect(profile?.tagName).toBe("DIV");
    expect(profile?.querySelector("button, [aria-haspopup]")).toBeNull();
    expect(profile?.closest(".userpanel__identity")).not.toBeNull();
    const row = document.querySelector(".userpanel__row");
    if (!row) throw new Error("button row missing");
    expect(row.contains(profile)).toBe(false);
    const labels = [...row.querySelectorAll("button")].map((b) => b.getAttribute("aria-label"));
    expect(labels).toEqual([
      "Mute microphone",
      "Microphone options",
      "Deafen",
      "Speaker options",
      "Share screen",
      "Turn on camera",
      expect.stringMatching(/^Disconnect from /),
      "More disconnect options",
    ]);
    // The gear sits in the identity row (it is no voice control); the connection quality is a
    // chip in the status strip, with the voice quality arrow beside it.
    const identity = document.querySelector(".userpanel__identity");
    expect(
      [...(identity?.querySelectorAll("button") ?? [])].map((b) => b.getAttribute("aria-label")),
    ).toEqual(["Quick settings"]);
    const strip = document.querySelector(".userpanel-strip");
    expect(strip?.querySelector("button[aria-label='Connection info']")).not.toBeNull();
    expect(strip?.querySelector("button[aria-label='Voice quality']")).not.toBeNull();
    await joinVoice();
    expect(profile?.querySelector(".userpanel__status")).not.toHaveTextContent("Read-only");
    expect(profile?.querySelector(".userpanel__status")?.textContent).not.toBe("");
  });

  it("shows the own playing track in the status line, with the full text as tooltip", async () => {
    await setup();
    await joinVoice();
    const status = () => document.querySelector<HTMLElement>(".userpanel__status");
    const normal = status()?.textContent ?? "";
    const self = (await api.sessionSnapshot(1))?.selfSession ?? -1;
    const track = {
      title: "A very long song title",
      artist: "Band",
      album: null,
      hasCover: false,
      positionMs: 1000,
      durationMs: 200_000,
      playing: true,
    };
    act(() => {
      api.mock.emit("nowPlayingChanged", { serverId: 1, session: self, track });
    });
    expect(status()).toHaveTextContent("Band – A very long song title");
    expect(status()).toHaveAttribute("data-tooltip", "Band – A very long song title");
    expect(status()?.querySelector("svg.userpanel__status-icon")).not.toBeNull();
    // Paused or stopped: the usual status line again.
    act(() => {
      api.mock.emit("nowPlayingChanged", {
        serverId: 1,
        session: self,
        track: { ...track, playing: false },
      });
    });
    expect(status()?.textContent).toBe(normal);
    expect(status()?.querySelector("svg")).toBeNull();
    act(() => {
      api.mock.emit("nowPlayingChanged", { serverId: 1, session: self, track });
    });
    act(() => {
      api.mock.emit("nowPlayingChanged", { serverId: 1, session: self, track: null });
    });
    expect(status()?.textContent).toBe(normal);
  });

  it("puts the own game before the own track and names both in the tooltip", async () => {
    await setup();
    await joinVoice();
    const status = () => document.querySelector<HTMLElement>(".userpanel__status");
    const self = (await api.sessionSnapshot(1))?.selfSession ?? -1;
    act(() => {
      api.mock.emit("nowPlayingChanged", {
        serverId: 1,
        session: self,
        track: {
          title: "Song",
          artist: "Band",
          album: null,
          hasCover: false,
          positionMs: 0,
          durationMs: null,
          playing: true,
        },
      });
      api.mock.emit("nowGamingChanged", {
        serverId: 1,
        session: self,
        game: { name: "Factorio", hasIcon: false, playedMs: 0, canJoin: false },
      });
    });
    expect(status()).toHaveTextContent("Factorio");
    expect(status()).toHaveAttribute("data-tooltip", "Playing Factorio · Listening to Band – Song");
    expect(status()?.querySelector("svg.userpanel__status-icon")).not.toBeNull();
    act(() => {
      api.mock.emit("nowGamingChanged", { serverId: 1, session: self, game: null });
    });
    expect(status()).toHaveTextContent("Band – Song");
  });

  it("shows the own track under the name while the strip keeps the read-only state", async () => {
    await setup();
    const self = (await api.sessionSnapshot(1))?.selfSession ?? -1;
    act(() => {
      api.mock.emit("nowPlayingChanged", {
        serverId: 1,
        session: self,
        track: {
          title: "Song",
          artist: "",
          album: null,
          hasCover: false,
          positionMs: 0,
          durationMs: null,
          playing: true,
        },
      });
    });
    expect(document.querySelector(".userpanel__status")).toHaveTextContent("Song");
    expect(document.querySelector(".userpanel-strip")).toHaveTextContent("Read-only");
  });

  it("cuts a long name off on one line, with the full name as tooltip (#246)", async () => {
    await setup();
    const snapshot = await api.sessionSnapshot(1);
    const self = snapshot?.users.find((u) => u.session === snapshot.selfSession);
    if (!self) throw new Error("self missing");
    const long = "Maximilian Schmi";
    act(() => {
      api.mock.emit("userUpserted", { serverId: 1, user: { ...self, name: long } });
    });
    const name = await screen.findByText(long);
    expect(name).toHaveClass("userpanel__name");
    expect(name).toHaveAttribute("data-tooltip", long);
    expect(name).toHaveAttribute("data-tooltip-overflow");
    // jsdom does not apply the stylesheet, so assert the rules themselves.
    const css = readFileSync(
      resolve(process.cwd(), "ui/src/features/userpanel/userpanel.css"),
      "utf8",
    );
    const rule = (selector: string) =>
      new RegExp(`^${selector.replace(".", "\\.")} \\{([^}]*)\\}`, "m").exec(css)?.[1] ?? "";
    expect(rule(".userpanel__name")).toMatch(/white-space: nowrap;/);
    expect(rule(".userpanel__name")).toMatch(/text-overflow: ellipsis;/);
    expect(rule(".userpanel__text")).toMatch(/min-width: 0;/);
    expect(rule(".userpanel__toggle")).toMatch(/flex: none;/);
    expect(rule(".userpanel")).not.toMatch(/border-top/);
  });

  it("fills the mic button with the live input level, throttled, and hides it while muted", async () => {
    await setup();
    await joinVoice();
    vi.useFakeTimers();
    try {
      const fill = () => mute().querySelector(".userpanel__level");
      expect(fill()).not.toBeNull();
      act(() => {
        api.mock.emit("micLevel", { level: 0.8 });
        api.mock.emit("micLevel", { level: 0.6 });
        vi.advanceTimersByTime(LEVEL_FRAME_MS);
      });
      // Several events within one frame give a single paint with the newest level.
      expect(mute().style.getPropertyValue("--mic-level")).toBe("0.600");
      expect(mute()).toHaveAttribute("data-active");
      act(() => {
        for (let i = 0; i < 20; i++) {
          api.mock.emit("micLevel", { level: 0 });
          vi.advanceTimersByTime(LEVEL_FRAME_MS);
        }
      });
      expect(mute().style.getPropertyValue("--mic-level")).toBe("0.000");
      expect(mute()).not.toHaveAttribute("data-active");
    } finally {
      vi.useRealTimers();
    }
    fireEvent.click(mute());
    await waitFor(() => {
      expect(mute()).toHaveAttribute("aria-pressed", "true");
    });
    expect(mute().querySelector(".userpanel__level")).toBeNull();
    act(() => {
      api.mock.emit("micLevel", { level: 0.9 });
    });
    await new Promise((r) => setTimeout(r, LEVEL_FRAME_MS + 10));
    expect(mute().style.getPropertyValue("--mic-level")).toBe("");
  });

  it("has no accessibility violations (panel, menu and dialog)", async () => {
    await setup();
    const { container } = { container: document.body };
    expect(await axeViolations(container)).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Quick settings" }));
    const menu = await screen.findByRole("menu", { name: "Quick settings" });
    // The popover is a portal outside the app's landmarks; check its own tree.
    expect(await axeViolations(menu)).toEqual([]);
    await openMenuItem("Edit profile");
    await act(async () => {
      await Promise.resolve();
    });
    expect(await axeViolations(container)).toEqual([]);
  });

  describe("push-to-talk", () => {
    const pttSettings: Partial<Settings> = { talkMode: "pushToTalk", pttKey: "Ctrl+KeyA" };
    const mic = () => screen.getByRole("button", { name: "Mute microphone" });
    const crossed = () => mic().querySelectorAll("svg").length === 2;
    const selfSession = async () => (await api.sessionSnapshot(1))?.selfSession ?? -1;

    it("shows a crossed-out mic without level while the key is not held", async () => {
      await setup(true, false, pttSettings);
      await joinVoice();
      await waitFor(() => {
        expect(mic()).toHaveAttribute("data-tooltip", "Push-to-talk: hold Ctrl+A to talk");
      });
      expect(crossed()).toBe(true);
      expect(mic()).toHaveAttribute("aria-pressed", "false");
      expect(mic()).toHaveAttribute("data-ptt-idle");
      expect(mic().querySelector(".userpanel__level")).toBeNull();
    });

    it("shows the normal mic with level while the key is held", async () => {
      await setup(true, false, pttSettings);
      await joinVoice();
      await waitFor(() => {
        expect(mic()).toHaveAttribute("data-ptt-idle");
      });
      const session = await selfSession();
      act(() => {
        api.mock.emit("talkStateChanged", { serverId: 1, session, talking: true });
      });
      expect(crossed()).toBe(false);
      expect(mic()).not.toHaveAttribute("data-ptt-idle");
      expect(mic().querySelector(".userpanel__level")).not.toBeNull();
      act(() => {
        api.mock.emit("talkStateChanged", { serverId: 1, session, talking: false });
      });
      expect(crossed()).toBe(true);
    });

    it("keeps the muted look distinct from the idle look", async () => {
      await setup(true, false, pttSettings);
      await joinVoice();
      await waitFor(() => {
        expect(mic()).toHaveAttribute("data-ptt-idle");
      });
      fireEvent.click(mic());
      await waitFor(() => {
        expect(mic()).toHaveAttribute("aria-pressed", "true");
      });
      expect(crossed()).toBe(true);
      expect(mic()).not.toHaveAttribute("data-ptt-idle");
    });

    it("leaves voice activation unchanged", async () => {
      await setup();
      await joinVoice();
      expect(crossed()).toBe(false);
      expect(mic()).not.toHaveAttribute("data-ptt-idle");
      expect(mic()).not.toHaveAttribute("data-tooltip");
      expect(mic().querySelector(".userpanel__level")).not.toBeNull();
    });
  });
});

describe("quick settings (FR-1.66)", () => {
  const gear = () => screen.getByRole("button", { name: "Quick settings" });
  /** Opens the Sharing submenu (#1068, #1119). */
  const openSharing = async () => {
    fireEvent.click(await screen.findByRole("menuitem", { name: "Sharing" }));
  };

  it("opens on right-click and saves a switch right away", async () => {
    await setup();
    fireEvent.contextMenu(gear(), { clientX: 10, clientY: 10 });
    await openSharing();
    const links = await screen.findByRole("menuitemcheckbox", {
      name: /^Link previews and embeds/u,
    });
    expect(links).toHaveAttribute("aria-checked", "true");
    fireEvent.click(links);
    await waitFor(async () => {
      expect((await api.settingsGet()).linkPreviews).toBe(false);
    });
    expect(links).toHaveAttribute("aria-checked", "false");
    expect(openSettings).not.toHaveBeenCalled();
  });

  it("opens with Shift+F10, applies the theme at once and Escape returns focus", async () => {
    await setup();
    gear().focus();
    fireEvent.keyDown(gear(), { key: "F10", shiftKey: true });
    const dark = await screen.findByRole("menuitemradio", { name: "Dark" });
    await waitFor(() => {
      expect(screen.getByRole("menu", { name: "Quick settings" })).toContainElement(
        document.activeElement as HTMLElement,
      );
    });
    fireEvent.click(dark);
    await waitFor(() => {
      expect(document.documentElement.dataset.theme).toBe("dark");
    });
    await waitFor(() => {
      expect(dark).toHaveAttribute("aria-checked", "true");
    });
    fireEvent.keyDown(screen.getByRole("menu", { name: "Quick settings" }), { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "Quick settings" })).toBeNull();
    expect(gear()).toHaveFocus();
  });

  it("switches the talk mode to always on", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    const always = await screen.findByRole("menuitemradio", { name: "Always on" });
    expect(always).toHaveAttribute("aria-checked", "false");
    fireEvent.click(always);
    await waitFor(async () => {
      expect((await api.settingsGet()).talkMode).toBe("continuous");
    });
    await waitFor(() => {
      expect(always).toHaveAttribute("aria-checked", "true");
    });
  });

  it("moves through the rows with the arrow keys, Home and End", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    const menu = await screen.findByRole("menu", { name: "Quick settings" });
    await waitFor(() => {
      expect(menu).toContainElement(document.activeElement as HTMLElement);
    });
    fireEvent.keyDown(menu, { key: "Home" });
    const first = document.activeElement;
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(document.activeElement).not.toBe(first);
    fireEvent.keyDown(menu, { key: "ArrowUp" });
    expect(document.activeElement).toBe(first);
    fireEvent.keyDown(menu, { key: "End" });
    expect(menu).toContainElement(document.activeElement as HTMLElement);
    expect(document.activeElement).not.toBe(first);
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(document.activeElement).toBe(first);
  });

  it("steps through a segmented control with the horizontal arrows", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    const always = await screen.findByRole("menuitemradio", { name: "Always on" });
    always.focus();
    const radios = within(always.parentElement as HTMLElement).getAllByRole("menuitemradio");
    const at = radios.indexOf(always);
    fireEvent.keyDown(always, { key: "ArrowRight" });
    expect(radios[(at + 1) % radios.length]).toHaveFocus();
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: "ArrowLeft" });
    expect(always).toHaveFocus();
  });

  it("closes with Tab and on a click outside", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    const menu = await screen.findByRole("menu", { name: "Quick settings" });
    fireEvent.keyDown(menu, { key: "Tab" });
    expect(screen.queryByRole("menu", { name: "Quick settings" })).toBeNull();
    fireEvent.contextMenu(gear());
    await screen.findByRole("menu", { name: "Quick settings" });
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("menu", { name: "Quick settings" })).toBeNull();
  });

  it("toggles now playing and a normal click reopens the menu", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    await openSharing();
    fireEvent.click(
      await screen.findByRole("menuitemcheckbox", { name: /^Share what I.m listening to/u }),
    );
    await waitFor(async () => {
      expect((await api.settingsGet()).nowPlaying).toBe(true);
    });
    fireEvent.keyDown(screen.getByRole("menu", { name: "Quick settings" }), { key: "Escape" });
    fireEvent.click(gear());
    expect(await screen.findByRole("menu", { name: "Quick settings" })).toBeInTheDocument();
  });

  it("opens the full settings from the footer link and closes the menu", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    fireEvent.click(await screen.findByRole("menuitem", { name: /All settings/ }));
    expect(openSettings).toHaveBeenCalled();
    expect(screen.queryByRole("menu", { name: "Quick settings" })).toBeNull();
  });

  it("offers profile and registration rows when connected and unregistered", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    fireEvent.click(await screen.findByRole("menuitem", { name: /^Edit profile/u }));
    expect(screen.queryByRole("menu", { name: "Quick settings" })).toBeNull();
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
  });

  it("opens the register dialog from the quick settings", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    const row = await screen.findByRole("menuitem", { name: /^Register on this server/u });
    const tip = screen.getByRole("menuitem", { name: "About Register on this server" });
    expect(tip).toHaveAttribute("data-tooltip", "Keeps your name and avatar on this server");
    fireEvent.click(row);
    expect(screen.queryByRole("menu", { name: "Quick settings" })).toBeNull();
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
  });

  it("toggles now gaming from the quick settings", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    await openSharing();
    fireEvent.click(
      await screen.findByRole("menuitemcheckbox", { name: /^Share the game I.m playing/u }),
    );
    await waitFor(async () => {
      expect((await api.settingsGet()).nowGaming).toBe(true);
    });
  });

  it("groups the rows and keeps every explanation behind a ?", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    await openSharing();
    const links = await screen.findByRole("menuitemcheckbox", { name: /^Link previews/u });
    const notifications = screen.getByRole("group", { name: "Notifications" });
    expect(notifications).toContainElement(
      screen.getByRole("menuitemcheckbox", { name: /^Do Not Disturb/u }),
    );
    expect(notifications).toContainElement(
      screen.getByRole("menuitemradio", { name: "Everyone" }).closest(".quick-settings__row"),
    );
    for (const name of ["Notifications", "Appearance", "Account"]) {
      expect(screen.getByRole("group", { name })).toBeInTheDocument();
    }
    const row = links.closest(".quick-settings__row");
    expect(row?.querySelector(".quick-settings__hint")).toBeNull();
    expect(
      screen.getByRole("menuitem", { name: "About Link previews and embeds" }),
    ).toHaveAttribute("data-tooltip", "Sites see your IP address");
  });

  it("offers Read aloud below Do Not Disturb and turns it on", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    const row = await screen.findByRole("menuitemcheckbox", { name: /^Read aloud/u });
    const notifications = screen.getByRole("group", { name: "Notifications" });
    expect(notifications).toContainElement(row);
    const dnd = screen.getByRole("menuitemcheckbox", { name: /^Do Not Disturb/u });
    expect(dnd.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(row).toHaveAttribute("aria-checked", "false");
    expect(screen.getByRole("menuitem", { name: "About Read aloud" })).toHaveAttribute(
      "data-tooltip",
      "Reads new messages and events",
    );
    fireEvent.click(row);
    await waitFor(async () => {
      expect((await api.settingsGet()).readAloud.enabled).toBe(true);
    });
  });

  it("says why Read aloud is silent during Do Not Disturb", async () => {
    await setup();
    const settings = await api.settingsGet();
    await act(() =>
      api.settingsUpdate({ ...settings, readAloud: { ...settings.readAloud, enabled: true } }),
    );
    await act(() => api.dndSet(true));
    fireEvent.contextMenu(gear());
    const row = await screen.findByRole("menuitemcheckbox", { name: /^Read aloud/u });
    expect(await within(row).findByText("Silent while Do Not Disturb is on")).toBeVisible();
  });

  it("disables Read aloud with the reason when the system cannot speak", async () => {
    await setup();
    const settings = await api.settingsGet();
    await act(() =>
      api.settingsUpdate({ ...settings, readAloud: { ...settings.readAloud, enabled: true } }),
    );
    vi.spyOn(api, "readAloudCheck").mockResolvedValue({
      status: { availability: "notInstalled", silenced: null, speaking: null, waiting: [] },
      voices: [],
      screenReader: false,
    });
    fireEvent.contextMenu(gear());
    const row = await screen.findByRole("menuitemcheckbox", { name: /^Read aloud/u });
    expect(await within(row).findByText(/Speech Dispatcher\), which was not found/u)).toBeVisible();
    expect(row).toHaveAttribute("aria-disabled", "true");
  });

  it("reaches a row's ? with the arrow keys and closes the tip before the popover", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    const dnd = await screen.findByRole("menuitemcheckbox", { name: /^Do Not Disturb/u });
    await waitFor(() => {
      expect(dnd).toHaveFocus();
    });
    fireEvent.keyDown(dnd, { key: "ArrowRight" });
    const tip = screen.getByRole("menuitem", { name: "About Do Not Disturb" });
    expect(tip).toHaveFocus();
    fireEvent.keyDown(tip, { key: "ArrowLeft" });
    expect(dnd).toHaveFocus();

    // While a tooltip is on screen, Escape only closes that tip (the shared TooltipLayer owns it).
    fireEvent.keyDown(dnd, { key: "ArrowRight" });
    const shown = document.createElement("div");
    shown.setAttribute("role", "tooltip");
    document.body.append(shown);
    fireEvent.keyDown(tip, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "Quick settings" })).toBeInTheDocument();
    shown.remove();
    fireEvent.keyDown(tip, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "Quick settings" })).toBeNull();
  });

  it("keeps the unsupported hint in the tip of a dimmed row", async () => {
    await setup();
    vi.spyOn(api, "nowPlayingStatus").mockResolvedValue({ supported: false, track: null });
    fireEvent.contextMenu(gear());
    await openSharing();
    const row = await screen.findByRole("menuitemcheckbox", {
      name: /^Share what I.m listening to/u,
    });
    expect(row).toHaveAttribute("aria-disabled", "true");
    expect(
      screen.getByRole("menuitem", { name: "About Share what I'm listening to" }),
    ).toHaveAttribute("data-tooltip", "Not available on macOS");
  });

  describe("Sharing group (#1068)", () => {
    const header = () => screen.findByRole("menuitem", { name: "Sharing" });

    it("is closed by default, sits right above Beta and counts its seven settings", async () => {
      await setup();
      fireEvent.contextMenu(gear());
      const head = await header();
      expect(head).toHaveAttribute("aria-haspopup", "menu");
      expect(head).toHaveAttribute("aria-expanded", "false");
      expect(head).not.toHaveAttribute("aria-controls");
      expect(head.querySelector(".quick-settings__count")).toHaveTextContent("7");
      expect(head.nextElementSibling).toBe(screen.getByRole("menuitem", { name: "Beta" }));
      expect(screen.queryByRole("menuitemcheckbox", { name: /^Link previews/u })).toBeNull();
      fireEvent.click(head);
      expect(head).toHaveAttribute("aria-expanded", "true");
      const submenu = screen.getByRole("menu", { name: "Sharing" });
      expect(head).toHaveAttribute("aria-controls", submenu.id);
      const labels = [
        ...submenu.querySelectorAll(".quick-settings__row .quick-settings__label"),
      ].map((label) => label.textContent);
      expect(labels).toEqual([
        "Share what I'm listening to",
        "Share the game I'm playing",
        "Receive files",
        "Share my channel history",
        "Link previews and embeds",
        "Offer full-size images",
        "Load full-size images",
        "Sharing settings",
      ]);
      expect(within(submenu).queryByText("Beta")).toBeNull();
      // A second click keeps it open: the hover may already have opened it.
      fireEvent.click(head);
      expect(screen.getByRole("menu", { name: "Sharing" })).toBeInTheDocument();
    });

    it("binds the receive files and history sync switches to the settings", async () => {
      await setup();
      fireEvent.contextMenu(gear());
      fireEvent.click(await header());
      const before = await api.settingsGet();
      fireEvent.click(screen.getByRole("menuitemcheckbox", { name: /^Receive files/u }));
      fireEvent.click(screen.getByRole("menuitemcheckbox", { name: /^Share my channel history/u }));
      await waitFor(async () => {
        const after = await api.settingsGet();
        expect(after.filesReceive).toBe(!before.filesReceive);
        expect(after.historySharing).toBe(!before.historySharing);
      });
    });

    it("opens the Sharing page from its last row and closes the menu", async () => {
      const openSection = vi.fn();
      setSettingsOpener(openSection);
      await setup();
      fireEvent.contextMenu(gear());
      fireEvent.click(await header());
      const link = screen.getByRole("menuitem", { name: "Sharing settings" });
      const submenu = screen.getByRole("menu", { name: "Sharing" });
      expect(submenu.lastElementChild).toBe(link);
      expect(link.previousElementSibling).toHaveAttribute("role", "separator");
      expect(link).toHaveTextContent(/^Sharing settings$/u);
      fireEvent.click(link);
      expect(screen.queryByRole("menu")).toBeNull();
      expect(openSection).toHaveBeenCalledWith("sharing");
      setSettingsOpener(null);
    });

    it("binds the full-size image switches to the settings", async () => {
      await setup();
      fireEvent.contextMenu(gear());
      fireEvent.click(await header());
      const offer = screen.getByRole("menuitemcheckbox", { name: /^Offer full-size images/u });
      const load = screen.getByRole("menuitemcheckbox", { name: /^Load full-size images/u });
      const before = await api.settingsGet();
      fireEvent.click(offer);
      fireEvent.click(load);
      await waitFor(async () => {
        const after = await api.settingsGet();
        expect(after.offerFullImages).toBe(!before.offerFullImages);
        expect(after.loadFullImages).toBe(!before.loadFullImages);
      });
    });
  });

  describe("Low-latency mode left Beta (#1099)", () => {
    it("sits in the Voice group, without a Beta badge, and is bound to the setting", async () => {
      await setup();
      fireEvent.contextMenu(gear());
      const voice = await screen.findByRole("group", { name: "Voice" });
      const lowLatency = within(voice).getByRole("menuitemcheckbox", {
        name: /^Low-latency mode/u,
      });
      expect(within(voice).queryByText("Beta")).toBeNull();
      const before = await api.settingsGet();
      fireEvent.click(lowLatency);
      await waitFor(async () => {
        expect((await api.settingsGet()).lowLatency).toBe(!before.lowLatency);
      });
    });
  });

  describe("Beta group (FR-1.73)", () => {
    const header = () => screen.findByRole("menuitem", { name: "Beta" });

    it("is closed by default and opens to the side on click", async () => {
      await setup();
      fireEvent.contextMenu(gear());
      const head = await header();
      expect(head).toHaveAttribute("aria-expanded", "false");
      expect(screen.queryByRole("menuitemcheckbox", { name: /^Positional audio/u })).toBeNull();
      fireEvent.click(head);
      expect(head).toHaveAttribute("aria-expanded", "true");
      expect(head).toHaveAttribute("aria-controls", screen.getByRole("menu", { name: "Beta" }).id);
      expect(screen.getByRole("menuitemcheckbox", { name: /^Positional audio/u })).toBeVisible();
      fireEvent.click(await screen.findByRole("menuitem", { name: "Sharing" }));
      expect(head).toHaveAttribute("aria-expanded", "false");
      expect(screen.queryByRole("menuitemcheckbox", { name: /^Positional audio/u })).toBeNull();
    });

    it("starts collapsed again on every open", async () => {
      await setup();
      fireEvent.contextMenu(gear());
      fireEvent.click(await header());
      fireEvent.keyDown(screen.getByRole("menu", { name: "Quick settings" }), { key: "Escape" });
      fireEvent.click(gear());
      expect(await header()).toHaveAttribute("aria-expanded", "false");
      expect(screen.queryByRole("menuitemcheckbox", { name: /^Positional audio/u })).toBeNull();
    });

    it("lists the same features as the Beta features card, with a count that follows them", async () => {
      await setup();
      fireEvent.contextMenu(gear());
      const head = await header();
      fireEvent.click(head);
      const group = screen.getByRole("menu", { name: "Beta" });
      const rows = group.querySelectorAll(".quick-settings__row");
      expect(head.querySelector(".quick-settings__count")).toHaveTextContent(String(rows.length));
      expect(
        [...rows].map((row) => row.querySelector(".quick-settings__label")?.textContent),
      ).toEqual(["Positional audio", "Positional audio viewer", "Game plugins"]);
      expect(
        within(group).queryByRole("menuitemcheckbox", { name: /full-size images/u }),
      ).toBeNull();
    });

    it("binds the switches to the settings", async () => {
      await setup();
      fireEvent.contextMenu(gear());
      fireEvent.click(await header());
      const positional = screen.getByRole("menuitemcheckbox", { name: /^Positional audio/u });
      const before = await api.settingsGet();
      fireEvent.click(positional);
      await waitFor(async () => {
        const after = await api.settingsGet();
        expect(after.positional.enabled).toBe(!before.positional.enabled);
      });
    });

    it("opens the game plugins in the full settings and closes the menu", async () => {
      const openSection = vi.fn();
      setSettingsOpener(openSection);
      await setup();
      fireEvent.contextMenu(gear());
      fireEvent.click(await header());
      fireEvent.click(screen.getByRole("menuitem", { name: "Game plugins" }));
      expect(screen.queryByRole("menu")).toBeNull();
      expect(openSection).toHaveBeenCalledWith("gaming");
      setSettingsOpener(null);
    });

    it("opens the positional audio viewer and closes the menu (FR-25.18)", async () => {
      await setup();
      fireEvent.contextMenu(gear());
      fireEvent.click(await header());
      fireEvent.click(screen.getByRole("menuitem", { name: "Positional audio viewer" }));
      expect(screen.queryByRole("menu")).toBeNull();
      expect(isPositionalViewerOpen()).toBe(true);
      closePositionalViewer();
    });

    it("opens and leaves the submenu with the keyboard", async () => {
      await setup();
      fireEvent.contextMenu(gear());
      const head = await header();
      // The menu moves focus to its first item once the settings load; wait for that so it
      // cannot steal the focus from the steps below.
      await waitFor(() => {
        expect(screen.getByRole("menu", { name: "Quick settings" })).toContainElement(
          document.activeElement as HTMLElement,
        );
      });
      head.focus();
      fireEvent.keyDown(head, { key: "ArrowRight" });
      const positional = await screen.findByRole("menuitemcheckbox", {
        name: /^Positional audio/u,
      });
      await waitFor(() => {
        expect(positional).toHaveFocus();
      });
      // Up and down stay inside the submenu and wrap there.
      fireEvent.keyDown(positional, { key: "ArrowUp" });
      expect(screen.getByRole("menuitem", { name: "Game plugins" })).toHaveFocus();
      fireEvent.keyDown(document.activeElement ?? head, { key: "ArrowDown" });
      expect(positional).toHaveFocus();
      fireEvent.keyDown(positional, { key: "ArrowLeft" });
      expect(head).toHaveFocus();
      expect(head).toHaveAttribute("aria-expanded", "false");
      fireEvent.keyDown(head, { key: "Enter" });
      await waitFor(() => {
        expect(screen.getByRole("menuitemcheckbox", { name: /^Positional audio/u })).toHaveFocus();
      });
      // Escape leaves only the submenu; the quick settings stay open.
      fireEvent.keyDown(document.activeElement ?? head, { key: "Escape" });
      expect(head).toHaveFocus();
      expect(screen.queryByRole("menu", { name: "Beta" })).toBeNull();
      expect(screen.getByRole("menu", { name: "Quick settings" })).toBeInTheDocument();
      fireEvent.keyDown(head, { key: " " });
      await waitFor(() => {
        expect(screen.getByRole("menu", { name: "Beta" })).toContainElement(
          document.activeElement as HTMLElement,
        );
      });
      // Down from the group row moves on in the main menu.
      fireEvent.keyDown(document.activeElement ?? head, { key: "ArrowLeft" });
      fireEvent.keyDown(head, { key: "ArrowDown" });
      expect(screen.getByRole("menuitem", { name: /All settings/u })).toHaveFocus();
    });
  });

  it("offers no window overlay switch any more (FR-2.33)", async () => {
    await setup();
    fireEvent.contextMenu(gear());
    await openSharing();
    await screen.findByRole("menuitemcheckbox", { name: /^Link previews/u });
    expect(screen.queryByRole("menuitemcheckbox", { name: /^Overlay/u })).toBeNull();
  });

  describe("disconnect menu (#154)", () => {
    const phone = () => screen.getByRole("button", { name: /^Disconnect from / });

    /** Connects a second saved server so the multi-server items appear. */
    async function connectSecond() {
      const added = await addServer({
        label: "Retro LAN",
        address: "retro.example",
        port: 64738,
        username: "tester",
        password: { kind: "keep" },
      });
      await act(() => api.connect(added.id, null, null));
      showServer(1);
      await waitFor(() => {
        expect(phone()).toBeInTheDocument();
      });
      return added.id;
    }

    it("opens on right-click, the menu key and the arrow, and Escape returns the focus", async () => {
      await setup();
      await screen.findByRole("button", { name: /^Disconnect from / });
      fireEvent.contextMenu(phone());
      expect(await screen.findByRole("menu", { name: "Disconnect options" })).toBeInTheDocument();
      fireEvent.keyDown(document.activeElement ?? phone(), { key: "Escape" });
      await waitFor(() => {
        expect(screen.queryByRole("menu")).not.toBeInTheDocument();
      });
      expect(phone()).toHaveFocus();

      fireEvent.keyDown(phone(), { key: "ContextMenu" });
      expect(await screen.findByRole("menu")).toBeInTheDocument();
      fireEvent.keyDown(document.activeElement ?? phone(), { key: "Escape" });
      await waitFor(() => {
        expect(screen.queryByRole("menu")).not.toBeInTheDocument();
      });

      fireEvent.click(screen.getByRole("button", { name: "More disconnect options" }));
      expect(await screen.findByRole("menu")).toBeInTheDocument();
    });

    it("keeps the left-click disconnect and shows no menu", async () => {
      await setup();
      const spy = vi.spyOn(api, "disconnect");
      fireEvent.click(await screen.findByRole("button", { name: /^Disconnect from / }));
      await waitFor(() => {
        expect(spy).toHaveBeenCalled();
      });
      expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    });

    it("offers only the disconnect while no server has voice", async () => {
      await setup();
      fireEvent.contextMenu(await screen.findByRole("button", { name: /^Disconnect from / }));
      await screen.findByRole("menu");
      expect(screen.queryByRole("menuitem", { name: "Leave voice" })).not.toBeInTheDocument();
      expect(
        screen.getByRole("menuitem", { name: /^Disconnect from / }),
      ).toHaveAccessibleDescription("Close the connection to this server");
      expect(screen.queryByRole("menuitem", { name: /all servers/u })).not.toBeInTheDocument();
      expect(screen.queryByRole("menuitem", { name: /^Switch voice to/u })).not.toBeInTheDocument();
    });

    it("leaves voice and stays connected, read-only, announcing it", async () => {
      await setup();
      await joinVoice();
      const spy = vi.spyOn(api, "voiceLeave");
      fireEvent.contextMenu(phone());
      fireEvent.click(await screen.findByRole("menuitem", { name: "Leave voice" }));
      await waitFor(() => {
        expect(spy).toHaveBeenCalled();
      });
      expect(await screen.findByText(READ_ONLY)).toBeInTheDocument();
      expect(phone()).toBeInTheDocument();
      expect(announcements.some((m) => m.startsWith("Left voice on"))).toBe(true);
      // Joining a channel gives voice back.
      await joinVoice();
    });

    it("moves voice to another connected server", async () => {
      await setup();
      const second = await connectSecond();
      await joinVoice();
      const spy = vi.spyOn(api, "channelJoin");
      fireEvent.contextMenu(phone());
      fireEvent.click(await screen.findByRole("menuitem", { name: "Switch voice to Retro LAN" }));
      await waitFor(() => {
        expect(spy).toHaveBeenCalledWith(second, expect.any(Number));
      });
      await waitFor(async () => {
        expect(await api.voiceServerGet()).toBe(second);
      });
    });

    it("asks before disconnecting from all servers; Cancel changes nothing", async () => {
      await setup();
      await connectSecond();
      const spy = vi.spyOn(api, "disconnect");
      fireEvent.contextMenu(phone());
      fireEvent.click(await screen.findByRole("menuitem", { name: "Disconnect from all servers" }));
      const dialog = await screen.findByRole("dialog");
      expect(dialog).toHaveTextContent("Disconnect from all 2 servers?");
      const cancel = within(dialog).getByRole("button", { name: "Cancel" });
      expect(cancel).toHaveFocus();
      fireEvent.click(cancel);
      await waitFor(() => {
        expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
      });
      expect(spy).not.toHaveBeenCalled();

      fireEvent.contextMenu(phone());
      fireEvent.click(await screen.findByRole("menuitem", { name: "Disconnect from all servers" }));
      fireEvent.click(
        within(await screen.findByRole("dialog")).getByRole("button", { name: "Disconnect" }),
      );
      await waitFor(() => {
        expect(spy).toHaveBeenCalledTimes(2);
      });
      expect(await api.connectionsList()).toHaveLength(0);
    });
  });
});

describe("states (#246)", () => {
  const strip = () => {
    const element = document.querySelector<HTMLElement>(".userpanel-strip");
    if (!element) throw new Error("status strip missing");
    return element;
  };
  const avatar = () => document.querySelector<HTMLElement>(".userpanel__avatar");
  const hangUpSlot = () => document.querySelector(".userpanel__split--empty");

  it("idle in voice: the channel with a live dot, the server as the subtitle", async () => {
    await setup();
    await joinVoice();
    expect(strip()).toHaveAttribute("data-message", "voice");
    expect(strip().querySelector(".userpanel-strip__dot")).not.toBeNull();
    expect(document.querySelector(".userpanel__status")).toHaveTextContent("Local test server");
    expect(avatar()).not.toHaveAttribute("data-talking");
    expect(document.querySelector(".userpanel__badge")).toBeNull();
  });

  it("talking: a ring on the avatar", async () => {
    await setup();
    await joinVoice();
    const session = (await api.sessionSnapshot(1))?.selfSession ?? -1;
    act(() => {
      api.mock.emit("talkStateChanged", { serverId: 1, session, talking: true });
    });
    expect(avatar()).toHaveAttribute("data-talking");
    act(() => {
      api.mock.emit("talkStateChanged", { serverId: 1, session, talking: false });
    });
    expect(avatar()).not.toHaveAttribute("data-talking");
  });

  it("muted and deafened: pressed buttons and a badge on the avatar", async () => {
    await setup();
    await joinVoice();
    fireEvent.click(mute());
    await waitFor(() => {
      expect(mute()).toHaveAttribute("aria-pressed", "true");
    });
    expect(document.querySelector(".userpanel__badge")).not.toBeNull();
    fireEvent.click(deafen());
    await waitFor(() => {
      expect(deafen()).toHaveAttribute("aria-pressed", "true");
    });
    expect(document.querySelector(".userpanel__badge")).not.toBeNull();
    expect(strip()).toHaveAttribute("data-message", "voice");
  });

  it("reconnecting: the attempt in the strip, controls off except hang-up", async () => {
    await setup();
    await joinVoice();
    act(() => {
      api.mock.loseConnection();
    });
    expect(strip()).toHaveAttribute("data-message", "reconnecting");
    expect(strip().querySelector(".userpanel-strip__message")).toHaveTextContent(
      "Reconnecting… 1/10",
    );
    expect(strip().querySelector(".userpanel-strip__spinner")).not.toBeNull();
    expect(mute()).toBeDisabled();
    expect(deafen()).toBeDisabled();
    expect(screen.getByRole("button", { name: /^Disconnect from / })).toBeEnabled();
    act(() => {
      api.mock.completeReconnect();
    });
    expect(strip()).toHaveAttribute("data-message", "voice");
  });

  it("connecting: the strip says so and the hang-up pill stays", async () => {
    await setup();
    act(() => {
      api.mock.emit("connectionStateChanged", {
        serverId: 1,
        state: { state: "connecting", serverId: 1 },
      });
    });
    expect(strip().querySelector(".userpanel-strip__message")).toHaveTextContent("Connecting…");
    expect(screen.getByRole("button", { name: /^Disconnect from / })).toBeInTheDocument();
    expect(hangUpSlot()).toBeNull();
  });

  it("not connected: same rows, controls off and an empty slot for hang-up", async () => {
    await setup(false);
    expect(strip()).toHaveAttribute("data-message", "disconnected");
    expect(strip().querySelector(".userpanel-strip__message")).toHaveTextContent("Not connected");
    expect(document.querySelector(".userpanel__status")).toHaveTextContent("Not connected");
    expect(mute()).toBeDisabled();
    expect(deafen()).toBeDisabled();
    expect(hangUpSlot()).not.toBeNull();
    expect(screen.queryByRole("button", { name: "Connection info" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Quick settings" })).toBeEnabled();
  });

  it("Do Not Disturb: a chip beside the message, nothing added", async () => {
    await setup();
    await joinVoice();
    await act(async () => {
      await api.dndSet(true);
    });
    const chip = within(strip()).getByRole("button", { name: "Do Not Disturb · manual" });
    expect(chip).toHaveTextContent("DND");
    expect(strip()).toHaveAttribute("data-message", "voice");
    expect(document.querySelectorAll(".userpanel > div")).toHaveLength(3);
  });

  it("low latency: a bolt chip while the channel's profile turns it on", async () => {
    await setup();
    await joinVoice();
    expect(screen.queryByRole("button", { name: "Low-latency mode" })).not.toBeInTheDocument();
    const snapshot = await api.sessionSnapshot(1);
    const channel = snapshot?.users.find((u) => u.session === snapshot.selfSession)?.channelId;
    await act(async () => {
      await api.channelAudioProfileSet(1, channel ?? 0, {
        musicQuality: null,
        lowLatency: true,
        bitrateKbps: null,
      });
    });
    expect(
      await within(strip()).findByRole("button", { name: "Low-latency mode" }),
    ).toHaveAttribute("data-tooltip", "Low-latency mode");
  });

  it("error: replaces the message as an alert until dismissed; the chips stay", async () => {
    await setup();
    await joinVoice();
    vi.spyOn(api, "setSelfMute").mockRejectedValueOnce(new Error("boom"));
    fireEvent.click(mute());
    const alert = await within(strip()).findByRole("alert");
    expect(alert).toHaveTextContent("Something went wrong. Please try again.");
    expect(strip()).toHaveAttribute("data-message", "error");
    expect(within(strip()).getByRole("button", { name: "Connection info" })).toBeInTheDocument();
    fireEvent.click(within(strip()).getByRole("button", { name: "Dismiss" }));
    expect(strip()).toHaveAttribute("data-message", "voice");
    expect(within(strip()).queryByRole("alert")).toBeNull();
  });

  it("read-only: the message with a Join button", async () => {
    await setup();
    expect(strip()).toHaveAttribute("data-message", "readOnly");
    expect(within(strip()).getByRole("button", { name: /^Join / })).toBeInTheDocument();
  });

  it("keeps three fixed-height rows that never wrap and fit the 15 rem sidebar", () => {
    // jsdom does not lay out, so check the rules (the E2E specs measure the real panel).
    const css = readFileSync(
      resolve(process.cwd(), "ui/src/features/userpanel/userpanel.css"),
      "utf8",
    );
    const rule = (selector: string) =>
      new RegExp(`^${selector.replace(/\./g, "\\.")} \\{([^}]*)\\}`, "m").exec(css)?.[1] ?? "";
    const rem = (selector: string, property: string) =>
      Number(new RegExp(`\\b${property}: ([\\d.]+)rem;`).exec(rule(selector))?.[1] ?? NaN);
    expect(rem(".userpanel__identity", "height")).toBe(2.5);
    expect(rem(".userpanel-strip", "height")).toBe(1.5);
    expect(rem(".userpanel__row", "height")).toBe(2);
    expect(rule(".userpanel__row")).toMatch(/flex-wrap: nowrap;/);
    // Rows 2.5 + 1.5 + 2, two 0.5 gaps, 0.75 + 0.5 padding: 8.25 rem in every state.
    expect(rule(".userpanel")).toMatch(/gap: var\(--space-2\);/);
    expect(rule(".userpanel")).toMatch(
      /padding: var\(--space-3\) var\(--space-3\) var\(--space-2\);/,
    );
    // Three pills (toggle and arrow) plus two gaps fit the 13.5 rem inside a 15 rem sidebar.
    const pill = rem(".userpanel__toggle", "width") + rem(".userpanel__arrow", "width");
    expect(pill).toBe(rem(".userpanel__split--empty", "width"));
    expect(3 * pill + 2 * 0.25).toBeLessThanOrEqual(15 - 2 * 0.75);
  });
});
