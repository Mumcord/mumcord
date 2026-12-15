import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../api";
import type { ServerState } from "../channels/serverStore";
import { onUiHotkey } from "./hotkeyBus";
import { channelAt, channelPath, runCameraHotkey, runHotkey } from "./runHotkey";

const announce = vi.hoisted(() => vi.fn());
vi.mock("../../a11y", () => ({ announce }));

const world = vi.hoisted(() => ({
  states: new Map<number, unknown>(),
  voice: null as number | null,
  shown: null as number | null,
}));
vi.mock("../channels/serverStore", () => ({
  getAllServerStates: () => world.states,
  getServerStateOf: (id: number) => world.states.get(id),
  getShownServerId: () => world.shown,
  getVoiceServerId: () => world.voice,
  selfUser: (s: ServerState) => (s.selfSession === null ? undefined : s.users.get(s.selfSession)),
}));

const joinPreviousChannel = vi.hoisted(() => vi.fn());
vi.mock("../channels/previousChannel", () => ({ joinPreviousChannel }));
const toggleRecording = vi.hoisted(() => vi.fn());
vi.mock("../recording/recordingActions", () => ({ toggleRecording }));
const togglePositionalViewer = vi.hoisted(() => vi.fn());
vi.mock("../positional/viewerStore", () => ({ togglePositionalViewer }));

function channel(id: number, parentId: number | null, name: string) {
  return [id, { id, parentId, name }] as const;
}

/** A connected server: Root > Lobby > Games, with the own user (session 7) in `selfChannel`. */
function server(selfChannel: number, connected = true): ServerState {
  return {
    connected,
    selfSession: 7,
    channels: new Map([channel(0, null, "Root"), channel(1, 0, "Lobby"), channel(2, 1, "Games")]),
    users: new Map([[7, { session: 7, channelId: selfChannel, selfMute: false, selfDeaf: true }]]),
  } as unknown as ServerState;
}

let api: MockApi;

beforeEach(() => {
  world.states = new Map();
  world.voice = null;
  world.shown = null;
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  setApi(undefined);
  vi.clearAllMocks();
});

describe("channel paths", () => {
  it("finds a channel by its names below the root and reads the path back", () => {
    const state = server(2);
    expect(channelAt(state, ["Lobby", "Games"])).toBe(2);
    expect(channelAt(state, [])).toBe(0);
    expect(channelAt(state, ["Lobby", "Missing"])).toBeNull();
    expect(channelAt(state, ["Nope", "Games"])).toBeNull();
    expect(channelPath(state, 2)).toEqual(["Lobby", "Games"]);
    expect(channelPath(state, 0)).toEqual([]);
  });
});

describe("runHotkey", () => {
  it("toggles the own mute and deafen on the voice server", async () => {
    world.states.set(1, server(1));
    world.voice = 1;
    const mute = vi.spyOn(api, "setSelfMute").mockResolvedValue(undefined);
    const deaf = vi.spyOn(api, "setSelfDeaf").mockResolvedValue(undefined);
    await runHotkey({ kind: "toggleMute" });
    await runHotkey({ kind: "toggleDeafen" });
    expect(mute).toHaveBeenCalledWith(true);
    expect(deaf).toHaveBeenCalledWith(false);
  });

  it("does nothing for mute without a connection", async () => {
    const mute = vi.spyOn(api, "setSelfMute").mockResolvedValue(undefined);
    await runHotkey({ kind: "toggleMute" });
    expect(mute).not.toHaveBeenCalled();
  });

  it("flips do-not-disturb", async () => {
    const before = (await api.dndState()).manual;
    const set = vi.spyOn(api, "dndSet");
    await runHotkey({ kind: "toggleDnd" });
    expect(set).toHaveBeenCalledWith(!before);
  });

  it("joins voice on the shown server and leaves it when already in voice", async () => {
    world.states.set(1, server(2));
    world.shown = 1;
    const join = vi.spyOn(api, "channelJoin").mockResolvedValue(undefined);
    const leave = vi.spyOn(api, "voiceLeave").mockResolvedValue(undefined);
    await runHotkey({ kind: "joinLeaveVoice" });
    expect(join).toHaveBeenCalledWith(1, 2);
    world.voice = 1;
    await runHotkey({ kind: "joinLeaveVoice" });
    expect(leave).toHaveBeenCalledOnce();
  });

  it("does not join voice when no server is shown", async () => {
    const join = vi.spyOn(api, "channelJoin").mockResolvedValue(undefined);
    await runHotkey({ kind: "joinLeaveVoice" });
    expect(join).not.toHaveBeenCalled();
  });

  it("switches the voice to the next connected server, wrapping around", async () => {
    world.states.set(1, server(1));
    world.states.set(2, server(2));
    world.states.set(3, server(0, false));
    world.voice = 1;
    const join = vi.spyOn(api, "channelJoin").mockResolvedValue(undefined);
    await runHotkey({ kind: "switchVoiceServer" });
    expect(join).toHaveBeenLastCalledWith(2, 2);
    world.voice = 2;
    await runHotkey({ kind: "switchVoiceServer" });
    expect(join).toHaveBeenLastCalledWith(1, 1);
  });

  it("does not switch the voice server when it is the only one connected", async () => {
    world.states.set(1, server(1));
    world.voice = 1;
    const join = vi.spyOn(api, "channelJoin").mockResolvedValue(undefined);
    await runHotkey({ kind: "switchVoiceServer" });
    expect(join).not.toHaveBeenCalled();
  });

  it("jumps to a stored channel path only while that server is connected", async () => {
    world.states.set(1, server(0));
    world.states.set(2, server(0, false));
    const join = vi.spyOn(api, "channelJoin").mockResolvedValue(undefined);
    await runHotkey({ kind: "switchChannel", serverId: 1, path: ["Lobby", "Games"] });
    expect(join).toHaveBeenCalledWith(1, 2);
    await runHotkey({ kind: "switchChannel", serverId: 1, path: ["Gone"] });
    await runHotkey({ kind: "switchChannel", serverId: 2, path: ["Lobby"] });
    expect(join).toHaveBeenCalledOnce();
  });

  it("goes back to the previous channel on the voice server, else the shown one", async () => {
    await runHotkey({ kind: "previousChannel" });
    expect(joinPreviousChannel).not.toHaveBeenCalled();
    world.shown = 4;
    await runHotkey({ kind: "previousChannel" });
    expect(joinPreviousChannel).toHaveBeenLastCalledWith(4);
    world.voice = 5;
    await runHotkey({ kind: "previousChannel" });
    expect(joinPreviousChannel).toHaveBeenLastCalledWith(5);
  });

  it("toggles positional audio in the settings and announces it", async () => {
    const before = (await api.settingsGet()).positional.enabled;
    await runHotkey({ kind: "togglePositional" });
    expect((await api.settingsGet()).positional.enabled).toBe(!before);
    expect(announce).toHaveBeenCalledOnce();
  });

  it("hands the positional viewer, recording and UI actions to their owners", async () => {
    await runHotkey({ kind: "openPositionalViewer" });
    expect(togglePositionalViewer).toHaveBeenCalledOnce();
    await runHotkey({ kind: "toggleRecording" });
    expect(toggleRecording).toHaveBeenCalledWith("hotkey");
    const column = vi.fn();
    const off = onUiHotkey("toggleMemberColumn", column);
    await runHotkey({ kind: "toggleMemberColumn" });
    expect(column).toHaveBeenCalledOnce();
    off();
    await runHotkey({ kind: "openMumcord" });
  });
});

describe("runCameraHotkey", () => {
  it("turns the camera off while it is on air", async () => {
    vi.spyOn(api, "cameraView").mockResolvedValue({
      state: "onAir",
      serverId: 3,
    } as unknown as Awaited<ReturnType<MockApi["cameraView"]>>);
    const off = vi.spyOn(api, "cameraTurnOff");
    await runCameraHotkey();
    expect(off).toHaveBeenCalledWith(3);
  });

  it("leaves an open preview alone", async () => {
    vi.spyOn(api, "cameraView").mockResolvedValue({
      state: "preview",
      serverId: 3,
    } as unknown as Awaited<ReturnType<MockApi["cameraView"]>>);
    const start = vi.spyOn(api, "cameraPreviewStart");
    const off = vi.spyOn(api, "cameraTurnOff");
    world.voice = 3;
    await runCameraHotkey();
    expect(start).not.toHaveBeenCalled();
    expect(off).not.toHaveBeenCalled();
  });

  it("opens the preview on the voice server, and does nothing without one", async () => {
    vi.spyOn(api, "cameraView").mockResolvedValue(null);
    const start = vi.spyOn(api, "cameraPreviewStart").mockResolvedValue(undefined);
    await runCameraHotkey();
    expect(start).not.toHaveBeenCalled();
    world.voice = 3;
    await runCameraHotkey();
    expect(start).toHaveBeenCalledWith(3);
  });
});
