import {
  act,
  fireEvent,
  render as rtlRender,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { MockApi, WatchParty } from "../../api";
import { applyLanguage } from "../../i18n";
import { getServerState } from "../channels/serverStore";
import { selectConversation } from "../channels/selection";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import { getRecording, resetRecordingStore } from "../recording/recordingStore";
import { resetScreenShareStore } from "../screenshare";
import { resetWatchPartyStore } from "../watchparty";
import { ChatActionRow } from "./ChatActionRow";
import { renderWithEmbeds as render, withEmbeds } from "../../app/testPreferences";

const VIDEO = "dQw4w9WgXcQ";
const LINK = `https://www.youtube.com/watch?v=${VIDEO}`;

let api: MockApi;
let own: number;

beforeAll(async () => {
  stubDialog();
  await applyLanguage("en");
});

beforeEach(async () => {
  api = await connectedMock({ bindStore: true });
  api.mock.emit("voiceServerChanged", { serverId: 1 });
  const { users, selfSession } = getServerState();
  own = users.get(selfSession ?? -1)?.channelId ?? -1;
  selectConversation({ kind: "channel", channelId: own });
});

afterEach(() => {
  vi.restoreAllMocks();
  resetWatchPartyStore();
  resetScreenShareStore();
  resetRecordingStore();
  resetAll();
});

const appsButton = () => screen.queryByRole("button", { name: /^Apps/ });
const openMenu = () => {
  fireEvent.click(screen.getByRole("button", { name: /^Apps/ }));
  return screen.getByRole("menu", { name: "Start together" });
};
const withOs = (os: string) => {
  const info = api.appInfo.bind(api);
  vi.spyOn(api, "appInfo").mockImplementation(async () => ({ ...(await info()), os }));
};
const asLinux = () => {
  withOs("linux x86_64");
};
/** Confirms the share start dialog that opens before the system's picker (FR-7.35). */
const chooseWhatToShare = async () => {
  fireEvent.click(
    await screen.findByRole("button", { name: "Choose what to share" }, { timeout: 5000 }),
  );
};

describe("visibility", () => {
  it("shows the Apps button in the chat of the own voice channel", () => {
    render(<ChatActionRow />);
    expect(appsButton()).toBeInTheDocument();
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("is gone in another channel's chat", () => {
    const other = [...getServerState().channels.keys()].find((id) => id !== own) ?? -1;
    selectConversation({ kind: "channel", channelId: other });
    const { container } = render(<ChatActionRow />);
    expect(container).toBeEmptyDOMElement();
  });

  it("is gone in a direct message", () => {
    selectConversation({ kind: "private", certHash: "abc" });
    const { container } = render(<ChatActionRow />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe("menu", () => {
  it("offers Share your screen and Watch together", () => {
    render(<ChatActionRow />);
    openMenu();
    expect(screen.getByRole("menuitem", { name: /^Share your screen/ })).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Watch together" })).toBeInTheDocument();
  });

  it("shows the reason next to a disabled entry and does not act", async () => {
    withOs("plan9");
    const start = vi.spyOn(api, "screenShareStart");
    render(<ChatActionRow />);
    openMenu();
    const share = screen.getByRole("menuitem", { name: /^Share your screen/ });
    await waitFor(() => {
      expect(share).toHaveAttribute("aria-disabled", "true");
    });
    expect(share).toHaveTextContent("isn't available on this system yet");
    fireEvent.click(share);
    expect(start).not.toHaveBeenCalled();
    expect(screen.getByRole("menu")).toBeInTheDocument();
  });

  it("moves with the arrow keys and closes with Escape, returning the focus", () => {
    render(<ChatActionRow />);
    const menu = openMenu();
    // Share screen, Watch together, Turn on camera, Start recording.
    const [first, second, third, fourth] = screen.getAllByRole("menuitem");
    expect(first).toHaveFocus();
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(second).toHaveFocus();
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(third).toHaveFocus();
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(fourth).toHaveFocus();
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(first).toHaveFocus();
    fireEvent.keyDown(menu, { key: "ArrowUp" });
    expect(fourth).toHaveFocus();
    fireEvent.keyDown(menu, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(appsButton()).toHaveFocus();
  });

  it("closes on a click outside", () => {
    render(<ChatActionRow />);
    openMenu();
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("menu")).toBeNull();
  });
});

describe("share toggle", () => {
  it("shows the live dot and pause, stop and viewers while sharing", async () => {
    asLinux();
    render(<ChatActionRow />);
    expect(appsButton()).toHaveAccessibleName("Apps");
    openMenu();
    const share = screen.getByRole("menuitem", { name: /^Share your screen/ });
    await waitFor(() => {
      expect(share).not.toHaveAttribute("aria-disabled");
    });
    fireEvent.click(share);
    await chooseWhatToShare();
    await waitFor(() => {
      expect(appsButton()).toHaveAccessibleName("Apps (you are sharing your screen)");
    });
    expect(appsButton()?.querySelector(".chat-apps__live")).not.toBeNull();
    openMenu();
    expect(screen.queryByRole("menuitem", { name: /^Share your screen/ })).toBeNull();
    expect(screen.getByRole("menuitem", { name: "Pause sharing" })).toBeInTheDocument();
    expect(screen.getByRole("group", { name: "Who is watching" })).toHaveTextContent(
      "Nobody is watching yet",
    );
    fireEvent.click(screen.getByRole("menuitem", { name: "Stop sharing" }));
    await waitFor(() => {
      expect(appsButton()).toHaveAccessibleName("Apps");
    });
  });
});

describe("share entry", () => {
  const shareItem = () => {
    openMenu();
    return screen.getByRole("menuitem", { name: /^Share your screen/ });
  };
  const ready = async () => {
    const item = shareItem();
    await waitFor(() => {
      expect(item).not.toHaveAttribute("aria-disabled");
    });
    return item;
  };
  const blockedWith = async (reason: string | RegExp) => {
    const item = shareItem();
    await waitFor(() => {
      expect(item).toHaveTextContent(reason);
    });
    expect(item).toHaveAttribute("aria-disabled", "true");
  };

  it("stays available with direct connections turned off while the relay can be used", async () => {
    asLinux();
    await api.settingsUpdate({ ...(await api.settingsGet()), allowDirectConnections: "no" });
    render(<ChatActionRow />);
    await ready();
  });

  it("names the reason when direct connections are off and there is no relay", async () => {
    asLinux();
    await api.relayForget(1);
    await api.settingsUpdate({ ...(await api.settingsGet()), allowDirectConnections: "no" });
    render(<ChatActionRow />);
    await blockedWith(/needs direct connections/);
  });

  it("names the reason when peer-to-peer is off", async () => {
    asLinux();
    await api.settingsUpdate({ ...(await api.settingsGet()), p2pMode: "off" });
    render(<ChatActionRow />);
    await blockedWith("Peer-to-peer is off.");
  });

  it("names the relay reason in relay-only mode without a relay", async () => {
    asLinux();
    await api.relayForget(1);
    await api.serverSetP2pModeOverride(1, "relayOnly");
    render(<ChatActionRow />);
    await blockedWith(/no relay/i);
  });

  it("notices peer-to-peer turned off since the last read when clicked", async () => {
    asLinux();
    const start = vi.spyOn(api, "screenShareStart");
    render(<ChatActionRow />);
    const item = await ready();
    await api.settingsUpdate({ ...(await api.settingsGet()), p2pMode: "off" });
    fireEvent.click(item);
    await blockedWith("Peer-to-peer is off.");
    expect(start).not.toHaveBeenCalled();
  });

  it("treats a closed picker as no error", async () => {
    asLinux();
    let finish: (value: null) => void = () => undefined;
    vi.spyOn(api, "screenShareStart").mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    const error = vi.spyOn(console, "error");
    render(<ChatActionRow />);
    fireEvent.click(await ready());
    await chooseWhatToShare();
    await act(async () => {
      finish(null);
      await Promise.resolve();
    });
    await ready();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(error).not.toHaveBeenCalled();
  });

  it("opens the start dialog first and starts nothing when it is cancelled", async () => {
    asLinux();
    const start = vi.spyOn(api, "screenShareStart");
    render(<ChatActionRow />);
    fireEvent.click(await ready());
    fireEvent.click(await screen.findByRole("button", { name: "Cancel" }, { timeout: 5000 }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(start).not.toHaveBeenCalled();
  });

  it("reports a failed start", async () => {
    asLinux();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    api.mock.failNext("screenShareStart", "internal", "capture failed");
    render(<ChatActionRow />);
    fireEvent.click(await ready());
    await chooseWhatToShare();
    expect(await screen.findByRole("alert")).toHaveTextContent("Screen sharing could not start.");
  });

  it("points to System Settings when macOS does not allow screen recording", async () => {
    asLinux();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    api.mock.failNext("screenShareStart", "permissionDenied", "screenRecording");
    render(<ChatActionRow />);
    fireEvent.click(await ready());
    await chooseWhatToShare();
    expect(await screen.findByRole("alert")).toHaveTextContent("Allow it in System Settings");
  });
});

describe("watch together", () => {
  const open = () => {
    openMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "Watch together" }));
    return screen.getByRole("textbox", { name: "YouTube link" });
  };

  it("starts the party without posting a chat message", async () => {
    const start = vi.spyOn(api, "watchPartyStart");
    const post = vi.spyOn(api, "sendChannelMessage");
    render(<ChatActionRow />);
    fireEvent.change(open(), { target: { value: ` ${LINK} ` } });
    fireEvent.click(screen.getByRole("button", { name: "Start" }));
    await waitFor(() => {
      expect(start).toHaveBeenCalledWith(1, VIDEO);
    });
    expect(post).not.toHaveBeenCalled();
  });

  it("rejects a link that is not a YouTube video", () => {
    const start = vi.spyOn(api, "watchPartyStart");
    render(<ChatActionRow />);
    fireEvent.change(open(), { target: { value: "https://example.com/watch?v=" + VIDEO } });
    fireEvent.click(screen.getByRole("button", { name: "Start" }));
    expect(screen.getByRole("alert")).toHaveTextContent("not a YouTube video link");
    expect(start).not.toHaveBeenCalled();
  });

  it("opens a dialog and closes it with Cancel and Escape", () => {
    render(<ChatActionRow />);
    open();
    expect(screen.getByRole("dialog", { name: "Watch together" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    open();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("uses the themed input class", () => {
    render(<ChatActionRow />);
    expect(open()).toHaveClass("settings-input");
  });

  it("offers the playlist instead of a second party while one runs", async () => {
    const party: WatchParty = {
      channelId: own,
      videoId: VIDEO,
      playing: true,
      positionMs: 0,
      participants: [],
      lastAction: null,
      joined: true,
      currentEntry: 0,
      playlist: [],
      skippedBy: null,

      positions: [],

      host: 0,
      history: [],
    };
    const add = vi.spyOn(api, "watchPartyAdd").mockResolvedValue(1);
    const start = vi.spyOn(api, "watchPartyStart");
    const post = vi.spyOn(api, "sendChannelMessage");
    render(<ChatActionRow />);
    act(() => {
      api.mock.emit("watchPartyChanged", { serverId: 1, party });
    });
    openMenu();
    fireEvent.click(screen.getByRole("menuitem", { name: "Add to playlist" }));
    expect(screen.getByRole("region", { name: "Up next" })).toBeInTheDocument();
    fireEvent.change(screen.getByRole("textbox", { name: "YouTube link" }), {
      target: { value: LINK },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    await waitFor(() => {
      expect(add).toHaveBeenCalledWith(1, VIDEO);
    });
    expect(post).not.toHaveBeenCalled();
    expect(start).not.toHaveBeenCalled();
  });
});

describe("embedded players switched off", () => {
  const openPrivacySettings = vi.fn();
  const renderOff = () => {
    rtlRender(<ChatActionRow />, { wrapper: withEmbeds(false, { openPrivacySettings }) });
  };

  it("lists Watch together disabled with the reason and a link to the privacy settings", () => {
    renderOff();
    const menu = openMenu();
    const watch = within(menu).getByRole("menuitem", { name: /^Watch together/ });
    expect(watch).toHaveAttribute("aria-disabled", "true");
    expect(watch).toHaveTextContent(
      "Turn on embedded players in Privacy settings to watch together",
    );
    fireEvent.click(watch);
    expect(screen.queryByRole("dialog")).toBeNull();
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Open Privacy settings" }));
    expect(openPrivacySettings).toHaveBeenCalledTimes(1);
  });

  it("starts Watch together as before when the switch is on", () => {
    render(<ChatActionRow />);
    const menu = openMenu();
    const watch = within(menu).getByRole("menuitem", { name: /^Watch together/ });
    expect(watch).not.toHaveAttribute("aria-disabled");
    expect(within(menu).queryByRole("menuitem", { name: "Open Privacy settings" })).toBeNull();
    expect(watch).not.toHaveTextContent("Privacy settings");
  });
});

describe("recording entry", () => {
  const recordItem = () => {
    openMenu();
    return screen.getByRole("menuitem", { name: /recording/ });
  };
  const status = {
    elapsedMs: 754_000,
    bytes: 0,
    slowDisk: false,
    reconnecting: false,
    tooManyPeople: false,
  };

  it("sits in the menu next to Share your screen, with the mode hint", () => {
    render(<ChatActionRow />);
    const item = recordItem();
    expect(item).toHaveTextContent("Start recording…");
    expect(item).toHaveTextContent("Mixed file or one file per person");
    expect(item).not.toHaveAttribute("aria-disabled");
    expect(screen.getByRole("menuitem", { name: /^Share your screen/ })).toBeInTheDocument();
  });

  it("starts through the consent notice and closes the menu", async () => {
    render(<ChatActionRow />);
    fireEvent.click(recordItem());
    expect(screen.queryByRole("menu")).toBeNull();
    await waitFor(() => {
      expect(getRecording().prompt).toEqual({ kind: "notice", then: "dialog" });
    });
  });

  it("shows REC with the time while recording and stops from the menu", async () => {
    const stop = vi.spyOn(api, "recordingStop");
    vi.spyOn(api, "recordingStatus").mockResolvedValue(status);
    render(<ChatActionRow />);
    const item = recordItem();
    await waitFor(() => {
      expect(item).toHaveTextContent("Stop recording");
    });
    expect(item).toHaveTextContent("REC 00:12:34");
    expect(item).toHaveAttribute("data-recording");
    fireEvent.click(item);
    await waitFor(() => {
      expect(stop).toHaveBeenCalled();
    });
  });

  it("names the reason and does nothing when the server does not allow recording", async () => {
    const snapshot = await api.sessionSnapshot(1);
    if (snapshot === null) throw new Error("snapshot missing");
    act(() => {
      api.mock.emit("serverSynced", {
        snapshot: { ...snapshot, info: { ...snapshot.info, recordingAllowed: false } },
      });
    });
    const toggle = vi.spyOn(api, "settingsGet");
    render(<ChatActionRow />);
    const item = recordItem();
    expect(item).toHaveTextContent("This server does not allow recording.");
    expect(item).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(item);
    expect(screen.getByRole("menu")).toBeInTheDocument();
    expect(toggle).not.toHaveBeenCalled();
  });

  it("asks to join voice when the shown server is not the voice server", () => {
    act(() => {
      api.mock.emit("voiceServerChanged", { serverId: null });
    });
    render(<ChatActionRow />);
    const item = recordItem();
    expect(item).toHaveTextContent("Join a voice channel to record.");
    expect(item).toHaveAttribute("aria-disabled", "true");
  });
});
