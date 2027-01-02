/**
 * In-memory engine for building and testing the UI before the real engine exists.
 * It follows the contract in docs/engine-api.md closely enough for UI flows, not the
 * Mumble protocol: no network, no audio.
 */
import { mockPublicServerPing, mockPublicServers } from "./mockPublicServers";
import type {
  CameraRoomView,
  CameraTile,
  CameraView,
  CompanionUpdate,
  CrashReport,
  DndState,
  ReadAloudStatus,
  FileCard,
  FileChip,
  InspectorView,
  LinkOutcome,
  MessageNotice,
  ActivityNotice,
  MumbleImportDone,
  MumbleImportFound,
  MumbleLinkStats,
  SystemDnd,
  SystemEchoReferenceStatus,
  WhisperSetup,
  WhisperState,
  WhisperTarget,
  WindowLook,
} from "../bindings/commands";
import { parseMumbleLink } from "../features/chat/mumbleLink";
import {
  defaultEvents,
  hasNotification,
  hasSound,
  outcomeOf,
} from "../features/notifications/events";
import type {
  AcceptedConversation,
  EmojiUsage,
  Reaction,
  ContextAction,
  ContextActionResult,
  ContextActionTarget,
  RegisteredUserEntry,
  BlockedUser,
  ActiveAudioProfile,
  BanEntry,
  PmConversationPrefs,
  PersonAction,
  PersonTarget,
  PrivateConversation,
  ApiError,
  AudioDevices,
  ChannelAudioProfile,
  ChannelInfo,
  AclRuleView,
  AclVerdict,
  ChannelAclView,
  ChannelResult,
  DenialKind,
  Right,
  ChatMessage,
  MessageChange,
  ConnectionState,
  ConnectionStats,
  LatencyEstimate,
  Conversation,
  ErrorCode,
  Friend,
  HistoryScope,
  Identity,
  PhoneTransfer,
  AudioInfo,
  InlineImage,
  LinkPreview,
  MusicEmbed,
  MessageRequest,
  MumbleLink,
  GameKey,
  GameOverlayEntry,
  MumblePlugin,
  InGameOverlayState,
  PmRequests,
  HotkeyConflict,
  HotkeysStatus,
  InAppShortcut,
  PttAvailability,
  PttMouseStatus,
  RelayInfo,
  RelayUnavailable,
  RemoteControlState,
  SavedServer,
  ServerInfo,
  ServerInput,
  EncoderStatus,
  EncoderSwitch,
  ActiveEncoder,
  LoweredReason,
  ScreenShare,
  SoundApp,
  ShareStartBlock,
  ServerSnapshot,
  ViewerQuality,
  QualityChoice,
  ShareFanout,
  Settings,
  TelemetryPreview,
  User,
  PluginPlatformSettings,
  RepositoryPreview,
  RepositoryView,
  WatchParty,
} from "../bindings/commands";
import {
  EngineError,
  type CommandName,
  type EngineCommands,
  type EventName,
  type EventPayloads,
  type MumcordApi,
  type ServerEventName,
  type Unsubscribe,
} from "./client";
import { createMockCamera } from "./mockCamera";
import { STRESS_SELF_CHANNEL_PATH, stressChannels, stressUsers } from "./mockStress";
import { createMockGamePlugins, gamePluginsVariant } from "./mockGamePlugins";
import { createMockInspector } from "./mockInspector";
import { createMockPopouts } from "./mockPopout";
import { createMockMumblePlugins, mumblePluginsVariant } from "./mockMumblePlugins";
import {
  createMockPositional,
  MOCK_POSITIONAL_SETTINGS,
  positionalVariant,
} from "./mockPositional";
import {
  createMockSoundPacks,
  DEMO_CUSTOM_SOUNDS,
  DEMO_PACK,
  soundPacksVariant,
  type MockCustomPick,
  type MockPackPick,
} from "./mockSoundPacks";
import { createMockUpdater } from "./mockUpdater";

export interface MockOptions {
  /** Saved crash reports the mock starts with (#568). */
  crashReports?: CrashReport[];
  /**
   * "fresh" simulates the first start (no identity, no servers, wizard pending); "demo" fills
   * the "ready" state with richer fictional data for screenshots, "demoFresh" is the first start
   * with demo behaviour. "stress" is "demo" on a big server (~300 channels, 1000 people) for
   * scale measurements. The demo seeds expose the API as `window.__mumcordMock` for the measuring
   * and screenshot scripts. Defaults to `VITE_MUMCORD_MOCK_SEED`, then "ready".
   */
  seed?: "fresh" | "ready" | "demo" | "demoFresh" | "stress";
  /** Simulated server: protocol version and listener limit. */
  serverVersion?: string;
  maxListeners?: number;
  /** Delay before connection events fire; 0 emits them synchronously (handy in tests). */
  connectDelayMs?: number;
  /**
   * What the import from the official Mumble client finds (issue #66); `null` = not installed.
   * Defaults to fictional data in the demo seeds and to `null` otherwise.
   */
  mumble?: MumbleImportFound | null;
}

/** Test and dev controls on top of the normal API. */
/** The entries of the spec 24 test script, plus one overlong label (mockup panel 2). */
const MOCK_CONTEXT_ACTIONS: readonly ContextAction[] = [
  { key: 1, label: "Show stats", server: false, channel: false, user: true },
  { key: 2, label: "Start trivia round", server: false, channel: true, user: false },
  { key: 3, label: "Show server rules", server: true, channel: false, user: false },
  { key: 4, label: "Ping", server: true, channel: true, user: true },
  {
    key: 5,
    label: "Remove all inactive players from every channel and send a summary to the moderators",
    server: false,
    channel: true,
    user: false,
  },
];

/** One message a mock history holder offers (see `MockControls.offerHistory`). */
export interface OfferedLine {
  senderName: string;
  body: string;
  sentAt: string;
  passedOn?: boolean;
}

export interface MockControls {
  emit<K extends EventName>(event: K, payload: EventPayloads[K]): void;
  /** Makes the next call of `command` fail with the given error. */
  failNext(command: CommandName, code: ErrorCode, message?: string): void;
  /**
   * `serverId` refuses every connect that does not bring `password` (a one-off one, else the one
   * last saved for the server), like a server with a password set.
   */
  requirePassword(serverId: number, password: string): void;
  /** The next connect to `serverId` asks for certificate trust first. */
  requireCertTrust(serverId: number, previousFingerprint?: string): void;
  /** Simulates an incoming message from another person; `file` makes it a file offer. */
  receiveMessage(
    conversation: Conversation,
    body: string,
    senderSession: number,
    file?: FileCard,
  ): ChatMessage;
  /**
   * What the next `historySyncRequest` for `channelId` finds in `holderName`'s history
   * (FR-1.60); without it, a sync finds nothing. A line with `passedOn` is one the holder only
   * had from someone else (spec 16 FR-16.52); `botLimit` makes the holder a history bot whose
   * read-back limit ends the page (spec 16 section 5.1).
   */
  offerHistory(
    channelId: number,
    holderName: string,
    lines: readonly OfferedLine[],
    botLimit?: boolean,
  ): void;
  /**
   * A history bot named `botName` that answers message searches of `channelId` from `lines`
   * (spec 16 section 5.2); `delayMs` holds each answer back, `slow` marks it as sent over
   * plugin data, `silent` never answers (the "did not answer" state).
   */
  offerSearchBot(
    channelId: number,
    botName: string,
    lines: readonly { senderName: string; body: string; sentAt: string }[],
    options?: { delayMs?: number; slow?: boolean; silent?: boolean },
  ): void;
  /**
   * The server (default: the current one) announces these menu entries for its connection
   * (spec 24); the mock hands them to the UI at once, as one `contextActionsChanged`.
   */
  setContextActions(actions: readonly ContextAction[], serverId?: number): void;
  /** The clicks on server entries the mock "sent", oldest first. */
  contextActionClicks(): readonly { serverId: number; key: number; target: ContextActionTarget }[];
  /** Simulates a dropped connection; the mock enters `reconnecting`. */
  loseConnection(): void;
  /** Ends a reconnect attempt successfully. */
  completeReconnect(): void;
  setTalking(session: number, talking: boolean): void;
  /** The server no longer lets the user listen to this channel (spec 17, FR-17.12). */
  endListening(channelId: number): void;
  /** After a connect the server did not take back `count` listened channels (FR-17.16). */
  reportListenRestore(count: number): void;
  /** Simulates a person starting (`kind`) or stopping (`null`) to whisper or shout to the user. */
  setIncomingWhisper(session: number, kind: "whisper" | "shout" | null): void;
  /** Marks a game plugin as installed as a Mumble plugin (FR-19.62): listed, never loaded, not switchable. */
  setGamePluginManagedElsewhere(id: string, managed: boolean): void;
  /** Shows or hides the one-time line about Game plugins in helper processes (FR-19.103). */
  setGamePluginsNotice(on: boolean): void;
  /** Replaces the installed third-party Mumble plugins (spec 19), e.g. to show a crash. */
  setMumblePlugins(plugins: readonly MumblePlugin[]): void;
  /** Pretends this run was started with `--no-mumble-plugins` (FR-19.4). */
  setMumblePluginsDisabledForRun(disabled: boolean): void;
  /** Makes whisper keys unavailable, like a native Wayland session. */
  setWhisperKeysUnavailable(unavailable: boolean): void;
  /** Changes what `connectionStats` reports while connected (e.g. a lower bitrate). */
  setConnectionStats(stats: Partial<ConnectionStats>): void;
  /**
   * Simulates that the app last quit while joined to `channelPath` on `serverId`: the next fresh
   * connect to that server offers to rejoin it (QA.9).
   */
  offerRejoin(serverId: number, channelPath: string[]): void;
  /** Whether the main window counts as focused for message notifications (default true). */
  setWindowFocused(focused: boolean): void;
  /** What the next "Import sound pack" picker answers: a valid pack (default), an invalid one or nothing. */
  setSoundPackPick(pick: MockPackPick): void;
  /** What the next "Replace sound" picker answers: a usable file (default), a too long one or nothing. */
  setCustomSoundPick(pick: MockCustomPick): void;
  /** Simulates the desktop's own Do Not Disturb (FR-3.112). */
  setSystemDnd(system: SystemDnd): void;
  /**
   * Forces what `systemEchoReferenceStatus` answers and announces it with
   * `systemEchoReferenceChanged`, like a capture that starts or fails (specs/20); `null` derives
   * the status from the settings again.
   */
  setSystemEchoReferenceStatus(status: SystemEchoReferenceStatus | null): void;
  /** System notifications `notifyMessage` "showed", oldest first. */
  desktopNotices(): readonly MessageNotice[];
  /** System notifications `notifyActivity` "showed", oldest first (#597). */
  activityNotices(): readonly ActivityNotice[];
  /** Sounds `notifyMessage` played for incoming messages, oldest first (QA.41). */
  messageSounds(): readonly ("message" | "mention")[];
  /** Simulates a person leaving the server, or being kicked or banned by `by`. */
  removeUser(session: number, by?: { actor: number | null; ban: boolean }): void;
  /** Simulates a person joining the server (or changing, if the session exists). */
  upsertUser(user: User): void;
  /**
   * What `personTarget` answers for a person (issue #253): the address the server shows, how long
   * they are connected, whether the ban list can be read, and the rights.
   */
  setPersonTarget(serverId: number, session: number, patch: Partial<PersonTarget>): void;
  /** Takes away the Enter permission of a channel; `MOCK_CHANNEL_PASSWORD` opens it (FR-2.78). */
  lockChannel(channelId: number): void;
  /** Changes a channel as a server update would, e.g. its user limit or permissions. */
  updateChannel(channelId: number, patch: Partial<Omit<ChannelInfo, "id">>): void;
  /** Renames a channel, like an admin on the server would. */
  renameChannel(channelId: number, name: string): void;
  /** Sets a channel's user limit, like an admin on the server would. */
  limitChannel(channelId: number, maxUsers: number): void;
  /** Stores a channel password without any details, like one saved before issue #146. */
  addBareChannelPassword(serverId: number, password: string): void;
  /**
   * Holds a chat request (with `note`) or a message request (with `messages`) from `senderSession`
   * on the focused server, like the engine does under "Friends only" (issue #141).
   */
  receivePmRequest(
    senderSession: number,
    request: Pick<MessageRequest, "chatRequest" | "note"> & { messages?: string[] },
  ): MessageRequest;
  /**
   * Which connected server the controls above act on (e.g. `receiveMessage`); by default the
   * server that connected last.
   */
  focusServer(serverId: number): void;
  /**
   * Other people's cameras in the room of `serverId` (spec 08): `camera_room` answers with it and
   * `cameraRoomChanged` reports it. The room's `open` follows `camera_room_set_open`.
   */
  setCameraRoom(serverId: number, tiles: CameraTile[], open?: boolean): void;
  /** The own camera as `camera_view` and `cameraChanged` report it; `null` is off. */
  setCameraView(view: CameraView | null): void;
}

export type MockApi = MumcordApi & {
  readonly mock: MockControls;
  /**
   * Fictional media data for the demo seeds (issue #163). The mock has no peer, so the media views
   * show this placeholder picture instead of a stream; it lets the views be seen and screenshotted.
   */
  readonly mediaDemo: MockMediaDemo;
};

export interface MockMediaDemo {
  readonly picture: string;
  readonly share: ScreenShare | null;
  readonly party: WatchParty | null;
  readonly quality: {
    quality: string;
    lowered: LoweredReason | null;
    switched: EncoderSwitch | null;
    width: number;
    height: number;
    fps: number;
    kbps: number;
    encoder: ActiveEncoder | null;
    viewers: ViewerQuality[];
    choice: QualityChoice;
    fanout: ShareFanout | null;
  } | null;
}

interface MockSession {
  state: ConnectionState;
  /** `null` until the session is synced. */
  snapshot: ServerSnapshot | null;
}

const SELF_SESSION = 1;

const NO_RELAY: RelayInfo = {
  bots: [],
  host: null,
  status: { kind: "none" },
  firstSeen: null,
  uses: [],
  broadcastMax: null,
  registeredOnly: false,
  version: null,
  fingerprint: null,
  previousFingerprint: null,
};

/** A relay announced by a bot and trusted since the first visit (spec 04, FR-4.20). */
const MOCK_RELAY: RelayInfo = {
  bots: ["RelayBot"],
  host: "relay.example.org",
  status: { kind: "available" },
  firstSeen: "2026-09-01T18:00:00Z",
  uses: ["images", "files", "screenShare"],
  broadcastMax: 25,
  registeredOnly: false,
  version: "0.3.1",
  fingerprint: null,
  previousFingerprint: null,
};

/** Per-server switches of a server that was just added. */
const NEW_SERVER_FLAGS = {
  alwaysConnectAtStart: false,
  wasVoiceServerAtQuit: false,
  notificationsMuted: false,
  groupMentionsMuted: false,
  themeId: null,
  identityId: null,
  p2pModeOverride: null,
} satisfies Partial<SavedServer>;
/** The one channel password the mock accepts (FR-2.78). */
export const MOCK_CHANNEL_PASSWORD = "secret";

/** A stored channel password with what the engine remembers about it (issue #146). */
interface MockChannelToken {
  token: string;
  label: string | null;
  channels: { channelId: number; path: string[] }[];
  lastUsedAt: string | null;
}

/** Channel path below the root, like the engine's. */
function mockChannelPath(channels: readonly ChannelInfo[], id: number): string[] {
  const path: string[] = [];
  let current = channels.find((c) => c.id === id);
  while (current?.parentId != null) {
    path.unshift(current.name);
    const parentId = current.parentId;
    current = channels.find((c) => c.id === parentId);
  }
  return path;
}
const MOCK_FINGERPRINT = "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99";

const DEFAULT_SETTINGS: Settings = {
  wizardCompleted: false,
  theme: "system",
  language: null,
  talkMode: "voiceActivation",
  voiceActivation: "automatic",
  voiceThresholdDbfs: -40,
  pttKey: null,
  allowMouseButtons: false,
  pttCompatibilityMode: false,
  globalHotkeys: true,
  hotkeys: [],
  inputDevice: null,
  outputDevice: null,
  noiseSuppression: true,
  noiseSuppressionBackend: "standard",
  echoCancellation: true,
  systemEchoReference: false,
  autoGain: true,
  inputGainPercent: 100,
  outputVolumePercent: 100,
  musicQuality: false,
  lowLatency: false,
  videoDucking: true,
  videoDuckingPercent: 30,
  listenDuckingPercent: 30,
  otherAppsDucking: false,
  otherAppsDuckingPercent: 30,
  otherAppsDuckingSelf: false,
  otherAppsDuckingExclusions: [],
  bitrateKbps: 96,

  closeBehaviour: "ask",
  chatDisplay: "cozy",
  soundTheme: "rich",
  notificationVolume: 100,
  soundPack: "lo-fi",
  soundFallbackPack: null,
  customSounds: [],
  events: defaultEvents(),

  keepActivityHistory: false,
  readAloud: {
    enabled: false,
    channelChat: true,
    privateMessages: true,
    mentionsOnly: false,
    joins: true,
    shares: false,
    systemMessages: false,
    voice: null,
    speedPercent: 100,
    volumePercent: 70,
    senderName: true,
    shortenLong: true,
  },
  logLevel: "info",
  logToDisk: true,
  durableSaves: true,
  sendDefaultAvatar: true,
  autostart: false,
  startMinimized: true,
  connectMuted: true,
  linkPreviews: true,
  linkPreviewsOnDisk: true,
  previewCacheDays: 7,
  historyMaxAgeDays: null,
  nowPlaying: false,
  nowGaming: false,
  historySharing: true,
  keyboardHints: true,
  announcements: true,
  skipLinks: true,
  offerFullImages: true,
  loadFullImages: true,
  positional: { enabled: false, minDistance: 1, maxDistance: 15, viewerOrientation: "facingUp" },
  maxConnectedServers: 5,
  appThemeId: "mumcord-dark",
  customThemes: [],
  visualEffects: true,
  hideEmptyChannels: false,
  talkingFirst: false,
  showWeakConnectionIcon: true,
  allowDirectConnections: "unset",
  p2pMode: "relayFirst",
  updateCheck: "unset",
  updateAutoDownload: false,
  pluginsUpdates: "auto",
  pluginsAllOff: false,
  pluginsBadgePlugin: null,
  pluginsMirrorUrl: null,
  pluginRegistryCache: true,
  developerMode: false,
  mumblePluginsAllowed: false,
  updateIntervalHours: 12,
  updateChannel: "stable",
  updateSkipped: null,
  appimageMenuEntry: "unset",
  windowOverlayNoticeShown: false,
  whatsNewAuto: true,
  whatsNewSeen: null,
  telemetryInstall: false,
  telemetryMetrics: false,
  telemetryAsked: false,
  setupPreset: null,
  privateMessages: {
    rule: "everyone",
    serverRules: [],
    allowCurrentChannel: true,
    allowAccepted: true,
    keepRequests: true,
  },
  blockedMessages: "collapse",
  forgetLocalMutesOnStart: false,
  filesReceive: true,
  filesMaxSize: "1G",
  filesSaveFolder: null,
  screenResolution: "auto",
  screenFps: "30",
  screenOptimize: "balanced",
  screenCodec: "auto",
  screenUploadLimit: "auto",
  screenSound: true,
  screenAskEachTime: true,
  screenUseGpu: true,
  cameraDeviceId: null,
  cameraSendQuality: "auto",
  cameraMirrorSelf: true,
  cameraDefaultBackground: { kind: "blur" },
  cameraBlurStrength: 50,
  cameraEffectQuality: "auto",
  cameraOffOnLock: true,
  cameraShow: "always",
  cameraDataSaver: false,
  cameraReduceMotion: "system",
  cameraStripPosition: "beside",
  cameraHotkey: null,
  remoteControl: false,
  remoteControlMicrophone: false,
  remoteTalkLimitSecs: 120,
  remoteControlNotice: true,
  recordingMode: "mixed",
  recordingFormat: "opus",
  recordingFolder: null,
  recordingAskBeforeStart: true,
  recordingNoticeConfirmed: false,
  emojiSkinTone: 0,
};

/** Fictional titles and covers for the demo party's videos (issue #163). */
/** "Show what's sent" (#908): the example reports, as the engine builds them for this machine. */
function mockTelemetryPreview(settings: Settings): TelemetryPreview {
  return {
    install: {
      v: 1,
      app_version: "0.14.0",
      os: "linux",
      arch: "x86_64",
      kind: "update",
      from_version: "0.13.0",
    },
    installSource: settings.telemetryInstall ? "pending" : "example",
    metrics: {
      v: 1,
      system: {
        app_version: "0.14.0",
        os: "linux",
        os_version: "6.17",
        os_distro: "Ubuntu 24.04",
        arch: "x86_64",
        cpu: "AMD Ryzen 7",
        cpu_model: "AMD Ryzen 7 5800X3D",
        ram_gb: 32,
        gpu: "NVIDIA GeForce RTX 40",
        gpu_model: "NVIDIA GeForce RTX 4070 Ti",
      },
      voice: {
        transport: "udp",
        latency_ms: 42,
        total_latency_ms: 88,
        packet_loss_pct: 0.4,
        jitter_buffer_ms: 40,
        send_bitrate_kbps: 64,
        server_limit_kbps: 128,
        audio_health: "good",
        dropouts: 0,
        late_frames: 3,
        concealed_frames: 2,
        processing_avg_ms: 1.2,
        processing_max_ms: 4.8,
        realtime_audio: true,
      },
      connection: {
        duration_s: 4320,
        reconnects: 1,
        error_codes: ["connection_timeout"],
        mumpeer_version: "0.5.1",
        mumbot_version: "0.9.0",
      },
    },
    metricsSource: "example",
  };
}

const DEMO_VIDEOS: Record<string, { title: string; hue: number }> = {
  dQw4w9WgXcQ: { title: "Northern Lights over a Quiet Lake", hue: 300 },
  tk1a2b3c4d5: { title: "Tide Pools at Dawn", hue: 190 },
  pr7c8d9e0f1: { title: "Desert Light, a Timelapse", hue: 20 },
  pl4a5n6t7e8: { title: "Build a Paper Lantern in 10 Minutes", hue: 250 },
};

/** Offline stand-in for the engine's link previews: a YouTube player card or a page card. */
function mockLinkPreview(url: string, demo: boolean): LinkPreview | null {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return null;
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
  const youtube = /^(?:www\.)?youtu(?:\.be|be\.com)$/.test(parsed.hostname)
    ? (parsed.searchParams.get("v") ?? parsed.pathname.split("/").pop() ?? "")
    : "";
  const music = mockMusic(parsed);
  if (music !== null) {
    return {
      url,
      siteName: null,
      title: MOCK_MUSIC_TITLES[music.kind] ?? "Midnight Signals",
      description: music.artist === null ? "Lumen Park · Single · 2025" : null,
      image: demoCover(music.service === "appleMusic" ? 20 : 330),
      video: null,
      music,
      isImage: false,
      isAudio: false,
    };
  }
  if (/^[\w-]{11}$/.test(youtube)) {
    const named = demo ? DEMO_VIDEOS[youtube] : undefined;
    return {
      url,
      siteName: "YouTube",
      title: named?.title ?? "Demo video",
      description: null,
      image: named === undefined ? null : demoCover(named.hue),
      video: {
        site: "youtube",
        playerUrl: `https://www.youtube-nocookie.com/embed/${youtube}?autoplay=1`,
        channel: "Demo channel",
      },
      music: null,
      isImage: false,
      isAudio: false,
    };
  }
  if (demo) {
    return {
      url,
      siteName: parsed.hostname,
      title: "Squad notes",
      description: "Fictional notes from last week's session.",
      image: demoPicture(),
      video: null,
      music: null,
      isImage: false,
      isAudio: false,
    };
  }
  return {
    url,
    siteName: parsed.hostname,
    title: `Preview of ${parsed.hostname}`,
    description: "Link previews come from the engine; this is mock data.",
    image: null,
    video: null,
    music: null,
    isImage: false,
    isAudio: false,
  };
}

const MOCK_MUSIC_TITLES: Partial<Record<MusicEmbed["kind"], string>> = {
  album: "Glass Harbour",
  playlist: "Night Drive Mix",
};

/** Offline stand-in for the engine's music link recognition (issue #262), by host only. */
function mockMusic(url: URL): MusicEmbed | null {
  const kind = /\/(album|playlist)\//.test(url.pathname)
    ? url.pathname.includes("/album/")
      ? "album"
      : "playlist"
    : "track";
  const id = url.pathname.split("/").pop() ?? "";
  switch (url.hostname) {
    case "open.spotify.com":
      return {
        service: "spotify",
        kind,
        playerUrl: `https://open.spotify.com/embed/${kind}/${id}`,
        artist: null,
      };
    case "soundcloud.com":
      return {
        service: "soundcloud",
        kind,
        playerUrl: `https://w.soundcloud.com/player/?url=${encodeURIComponent(url.href)}`,
        artist: "Lumen Park",
      };
    case "music.apple.com":
      return { service: "appleMusic", kind, playerUrl: null, artist: "Nora Vale" };
    case "tidal.com":
      return { service: "tidal", kind, playerUrl: null, artist: "Lumen Park" };
    case "tunes.example":
      return { service: "other", kind, playerUrl: null, artist: null };
    default:
      return null;
  }
}

/** A gradient cover with a ring, drawn in the browser; `null` without a canvas (tests). */
function demoCover(hue: number): string | null {
  const canvas = document.createElement("canvas");
  canvas.width = 96;
  canvas.height = 96;
  const context = canvas.getContext("2d");
  if (context === null) return null;
  const gradient = context.createLinearGradient(0, 0, 96, 96);
  gradient.addColorStop(0, `hsl(${String(hue)} 90% 70%)`);
  gradient.addColorStop(1, `hsl(${String(hue + 60)} 80% 55%)`);
  context.fillStyle = gradient;
  context.fillRect(0, 0, 96, 96);
  context.strokeStyle = "rgb(255 255 255 / 75%)";
  context.lineWidth = 4;
  context.beginPath();
  context.arc(48, 48, 22, 0, 2 * Math.PI);
  context.stroke();
  return canvas.toDataURL("image/png");
}

/** Offline stand-in for the engine's audio probe (issue #260); links with "broken" fail. */
function mockAudioInfo(url: string): AudioInfo | null {
  const ext = /\.([a-z0-9]+)$/i.exec(new URL(url).pathname)?.[1]?.toLowerCase();
  if (ext === undefined || url.includes("broken")) return null;
  const formats: Record<string, AudioInfo["format"]> = {
    mp3: "mp3",
    ogg: "ogg",
    opus: "ogg",
    m4a: "mp4",
    aac: "aac",
    wav: "wav",
    flac: "flac",
    webm: "webm",
  };
  const format = formats[ext];
  return format === undefined ? null : { url, format, size: 4_200_000 };
}

/** A few seconds of a soft chord as a WAV `data:` URL, standing in for any audio file. */
function mockAudioFile(): string {
  const rate = 8000;
  const samples = rate * 6;
  const bytes = new Uint8Array(44 + samples * 2);
  const view = new DataView(bytes.buffer);
  const text = (offset: number, value: string) => {
    for (let i = 0; i < value.length; i++) bytes[offset + i] = value.charCodeAt(i);
  };
  text(0, "RIFF");
  view.setUint32(4, 36 + samples * 2, true);
  text(8, "WAVEfmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, rate, true);
  view.setUint32(28, rate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  text(36, "data");
  view.setUint32(40, samples * 2, true);
  for (let i = 0; i < samples; i++) {
    const t = i / rate;
    const envelope = 0.5 + 0.5 * Math.sin(2 * Math.PI * 0.7 * t);
    const value =
      envelope * (Math.sin(2 * Math.PI * 220 * t) + 0.5 * Math.sin(2 * Math.PI * 330 * t));
    view.setInt16(44 + i * 2, Math.round(value * 6000), true);
  }
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return `data:audio/wav;base64,${btoa(binary)}`;
}

/** Offline stand-in for the engine's inline images: the same small picture for every http(s) URL. */
function mockInlineImage(url: string, demo: boolean): InlineImage | null {
  if (!/^https?:\/\//i.test(url)) return null;
  const src = demo ? DEMO_PHOTO : MOCK_DEFAULT_AVATAR;
  return { url, src, width: 320, height: 180, animated: false };
}

/** 1×1 PNG standing in for any image chosen as the default avatar. */
const MOCK_DEFAULT_AVATAR =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

const DEVICES: AudioDevices = {
  inputs: [
    { id: "mic-default", name: "Built-in Microphone", isDefault: true },
    { id: "mic-usb", name: "USB Headset", isDefault: false },
  ],
  outputs: [
    { id: "out-default", name: "Built-in Speakers", isDefault: true },
    { id: "out-usb", name: "USB Headset", isDefault: false },
  ],
};

/** The figures measured on a PipeWire machine with an 18 ms ping (issue #156), for both modes. */
function mockLatencyEstimate(lowLatency: boolean): LatencyEstimate {
  return lowLatency
    ? {
        lowLatency,
        packetMs: 10,
        inputBufferUs: 2667,
        encodeUs: 12500,
        networkUs: 9000,
        jitterUs: 10000,
        processingUs: 100,
        outputBufferUs: 13667,
        soundServerBlockUs: null,
        totalUs: 47934,
        otherModeTotalUs: 107134,
      }
    : {
        lowLatency,
        packetMs: 20,
        inputBufferUs: 10667,
        encodeUs: 26500,
        networkUs: 9000,
        jitterUs: 20000,
        processingUs: 300,
        outputBufferUs: 40667,
        soundServerBlockUs: null,
        totalUs: 107134,
        otherModeTotalUs: 47934,
      };
}

const DEFAULT_CONNECTION_STATS: ConnectionStats = {
  transport: "udp",
  rttMs: 24.5,
  lossPercent: 0,
  sendBitrateKbps: 72,
  serverMaxBandwidthKbps: 558,
  packetsSent: 0,
  packetsReceived: 0,
  // Fair because of network loss, like the issue #152 mockup.
  audio: {
    dropouts: 6,
    lateFrames: 18,
    concealedFrames: 172,
    jitterBufferMs: 40,
    processingAvgUs: 2100,
    processingMaxUs: 7400,
    realtime: false,
    rating: "fair",
    issue: "network",
    windowSecs: 120,
    recentDropouts: 0,
    recentLateFrames: 2,
    recentConcealedFrames: 25,
    recentReceivedFrames: 1175,
    recentProcessingMaxUs: 4800,
    dropoutsHistory: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    lateFramesHistory: [0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0],
    concealedHistory: [0, 1, 1, 0, 2, 3, 2, 4, 5, 3, 2, 2],
    processingMaxHistoryUs: [
      2900, 3100, 2800, 3300, 3000, 3600, 4800, 3900, 3500, 3200, 3700, 3400,
    ],
  },
  latency: mockLatencyEstimate(false),
};

const allow = {
  enter: true,
  textMessage: true,
  listen: true,
  registerSelf: false,
  speak: true,
  whisper: true,
  write: false,
  moveUsers: false,
  ban: false,
  kick: false,
  muteDeafen: false,
  makeChannel: false,
  makeTempChannel: false,
  linkChannel: false,
  register: false,
  resetUserContent: false,
};

const ENTER_BIT = 0x4;
const WRITE_BIT = 0x1;
const MAKE_TEMP_BIT = 0x400;

function isDenyAll(rule: AclRuleView): boolean {
  return (
    rule.userId === null && rule.group === "all" && rule.grant === 0 && rule.deny === ENTER_BIT
  );
}

function isTokenAllow(rule: AclRuleView): boolean {
  return (
    rule.userId === null &&
    rule.group !== null &&
    rule.group.startsWith("#") &&
    rule.group.length > 1 &&
    rule.grant === ENTER_BIT &&
    rule.deny === 0
  );
}

/** The channel's own part, as a save compares it (FR-10.43). */
function ownRules(acl: ChannelAclView): unknown {
  return {
    inheritAcls: acl.inheritAcls,
    rules: acl.rules.filter((r) => !r.inherited),
    groups: acl.groups.filter((g) => !g.inherited || g.add.length > 0 || g.remove.length > 0),
  };
}

/** The password the engine reads from the official client's two rules (FR-10.28). */
function withPasswordView(acl: ChannelAclView): ChannelAclView {
  const join = acl.rules.filter((r) => !r.inherited && ((r.grant | r.deny) & ENTER_BIT) !== 0);
  const tokens = join.filter(isTokenAllow);
  let password: ChannelAclView["password"] = { kind: "none" };
  if (join.length > 0) {
    password =
      join.length === 2 && join.some(isDenyAll) && tokens.length === 1
        ? { kind: "set", password: (tokens[0]?.group ?? "#").slice(1) }
        : { kind: "custom" };
  }
  return { ...acl, password };
}

function seedChannels(): ChannelInfo[] {
  return [
    {
      id: 0,
      parentId: null,
      name: "Root",
      position: 0,
      permissions: { ...allow, registerSelf: true },
      ...noDescription,
      maxUsers: null,
      temporary: false,
      links: [],
      enterRestricted: false,
    },
    {
      id: 1,
      parentId: 0,
      name: "Lobby",
      position: 0,
      permissions: { ...allow },
      description: MOCK_LOBBY_DESCRIPTION,
      hasDescription: true,
      maxUsers: null,
      temporary: false,
      links: [],
      enterRestricted: false,
    },
    // Like a long description on a real server: only announced, fetched on request.
    {
      id: 2,
      parentId: 0,
      name: "Raid",
      position: 1,
      permissions: { ...allow },
      description: null,
      hasDescription: true,
      maxUsers: null,
      temporary: false,
      links: [],
      enterRestricted: false,
    },
    {
      id: 3,
      parentId: 0,
      name: "AFK",
      position: 2,
      permissions: { ...allow, textMessage: false },
      ...noDescription,
      maxUsers: null,
      temporary: false,
      links: [],
      enterRestricted: false,
    },
  ];
}

/** A fictional official Mumble client for screenshots (issue #66); "Book Club" is a duplicate. */
export const DEMO_MUMBLE: MumbleImportFound = {
  format: "json",
  favourites: [
    ["Nordic Gamers", "nordic.example.org", true],
    ["Retro LAN", "retro.example.net", true],
    ["Coffee Club", "coffee.example.com", false],
    ["Pixel Harbor", "pixel.example.org", true],
    ["Silent Orbit", "orbit.example.net", false],
    ["Book Club", "books.example.com", false],
  ].map(([label, host, hasPassword]) => ({
    label: label as string,
    host: host as string,
    port: 64738,
    username: "Zoe",
    hasPassword: hasPassword as boolean,
    duplicate: false,
  })),
  favouritesFailed: false,
  certificate: {
    name: "",
    validUntil: null,
    needsPassword: true,
    alreadyImported: false,
  },
  inputDevice: { id: "pipewire:usb-headset", name: "USB Headset" },
  outputDevice: { id: "pipewire:speakers", name: "Speakers" },
  devicesMissing: false,
  pttKey: "Ctrl+Space",
  pttIssue: null,
  talkMode: "pushToTalk",
  outputVolumePercent: 80,
};

/** Password of the locked certificate in {@link DEMO_MUMBLE}. */
export const DEMO_MUMBLE_CERT_PASSWORD = "mumble";

/** Fictional demo data for screenshots (seed "demo"); example.org addresses only. */
const DEMO_SERVERS: [string, string][] = [
  ["Night Owls", "voice.example.org"],
  ["Studio Crew", "studio.example.org"],
  ["Weekend League", "league.example.net"],
  ["Book Club", "books.example.com"],
];

function demoChannels(serverName: string): ChannelInfo[] {
  const channel = (id: number, parentId: number, name: string, position: number) => ({
    id,
    parentId,
    name,
    position,
    // The demo user moderates, so the tree shows "Move users here…" and dragging (#172), the
    // server menu offers the ban list (#436), the person menu offers Kick… and Ban… (#253), and
    // the Server administration window grows its Registered users tab (#256), and the chat box
    // offers the admin commands (#378).
    permissions: {
      ...allow,
      moveUsers: true,
      ban: true,
      kick: true,
      muteDeafen: true,
      register: true,
    },
    description: DEMO_DESCRIPTIONS.get(id) ?? null,
    hasDescription: DEMO_DESCRIPTIONS.has(id),
    maxUsers: null,
    temporary: false,
    links: [],
    enterRestricted: false,
  });
  return [
    { ...channel(0, 0, serverName, 0), parentId: null },
    channel(1, 0, "Lobby", 0),
    channel(2, 0, "Gaming", 1),
    // A user limit and a link between the squads, for the channel info screenshots (#170).
    { ...channel(4, 2, "Squad A", 0), maxUsers: 5, links: [5] },
    { ...channel(5, 2, "Squad B", 1), links: [4] },
    // Full: six people in, for the user-limit screenshots (#172).
    { ...channel(6, 0, "Music Room", 2), maxUsers: 6 },
    channel(7, 0, "Study Hall", 3),
    { ...channel(3, 0, "AFK", 4), permissions: { ...allow, textMessage: false } },
  ];
}

/** Abstract head-and-shoulders picture on a gradient, standing in for an uploaded avatar. */
function demoAvatar(from: string, to: string): string {
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">` +
    `<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">` +
    `<stop offset="0" stop-color="${from}"/><stop offset="1" stop-color="${to}"/></linearGradient></defs>` +
    `<rect width="64" height="64" fill="url(#g)"/>` +
    `<circle cx="32" cy="25" r="11" fill="#fff" fill-opacity=".85"/>` +
    `<path d="M10 64c2-14 11-21 22-21s20 7 22 21z" fill="#fff" fill-opacity=".85"/></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

const DEMO_AVATARS = new Map<number, string>([
  [SELF_SESSION, demoAvatar("#14b8a6", "#3b82f6")],
  [2, demoAvatar("#f59e0b", "#db2777")],
  [5, demoAvatar("#6366f1", "#06b6d4")],
  [7, demoAvatar("#8b5cf6", "#ec4899")],
  [9, demoAvatar("#0ea5e9", "#22c55e")],
  [11, demoAvatar("#f43f5e", "#f97316")],
  [13, demoAvatar("#10b981", "#84cc16")],
  [15, demoAvatar("#a855f7", "#3b82f6")],
]);

/** Abstract landscape (sun over hills) standing in for a page picture or an inline image. */
function demoPicture(): string {
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 180">` +
    `<defs><linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">` +
    `<stop offset="0" stop-color="#0f172a"/><stop offset="1" stop-color="#f97316"/></linearGradient></defs>` +
    `<rect width="320" height="180" fill="url(#sky)"/>` +
    `<circle cx="236" cy="72" r="26" fill="#fde68a"/>` +
    `<path d="M0 130 L80 84 L160 128 L230 96 L320 140 V180 H0Z" fill="#1e293b"/>` +
    `<path d="M0 160 L110 132 L210 158 L320 136 V180 H0Z" fill="#0f172a"/></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

/** A made-up app icon for the mock's "Which app's sound?" list; the browser app has none. */
const MOCK_MUSIC_ICON =
  "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><rect width='24' height='24' rx='5' fill='%237c5cff'/><path d='M10 17V7l8-2v10' fill='none' stroke='white' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'/><circle cx='8' cy='17' r='2' fill='white'/><circle cx='16' cy='15' r='2' fill='white'/></svg>";

/**
 * The landscape of `demoPicture` as a WebP (640×360): inline images only accept raster pictures,
 * like the engine delivers them.
 */
const DEMO_PHOTO =
  "data:image/webp;base64,UklGRoQOAABXRUJQVlA4IHgOAABwhQCdASqAAmgBPm02mUkkIyKhIriIGIANiWdu/GgzBDS2XI3/df9y/8hl68//0/tWcaeI3Zmu38o5yZ4i1kfoueFfsX7y6g36V9gD+C/wr/Zfz3+79hD+k+gD+X/7P15PQx/+vUA///p++qTvI/9m/5vo1/////9v/0x/of+M/z3b/5m637B/9z1TMdnIjab3sAtLI1/aaPnKBPKd9F+j+wAV+HQO8e86Ogd4950dA7x7zo6B3j3nRzv94UKToDUnQGpOgNSdAak6A1J0BqToDUnQGpOgNSdAak6A1J0BqToDUnQGpOgNSdAak6A1J0BqU6XhRsBQmpbLa86XPSziAKE1LZbXnS56WcQBQmpbLa7b/ZgoLOQy0mHopyrT8lBZyGWkw9FOVafkoLOQy0mBWYeinKtPyUFnIZaTD0U5Vp+Sgs5DLSYeinKtPyUFglTiX8cvYxWxitjFbGK2MVsYrYjnFBhdOKX4G3V9w0MdU5h6Kcq0+gT8lBb/PV/zlf8tL/JR/xz/8Qv+94iyfob2F5pp8x2G1shrvNXA5XjJRXdBSWIWkw9FOVafkoLOQy0mHopyrT0ps1Tn/2R/QkPh3JQ8PrLlmHokADZCBH4/H4/H4/H4/H4/H4/H4/H4/H4/H4/H49ncM7noH92oHi9K/JQWEyELPBrgIeIJJwSUE4nrNBWccfIFEvSq6i4gBFBJqhqmfkn70r8lBZn++sbNzYgYVHXvGScElBZyGWkw69z11CfF+0h+p35rP/SXdGMBuxC0PoEsiuAGz+OPH7enoB7QBBkARVD9XuIWkw9FOVaenhX5b4ez/VwvLnoDm519NQtrpJnwz/8beqMRobIjs7s7YxU17lewq7TmLOQwz5nx7b2Tb+PRTlWn48wQ8Iyb5RuOnsKEI3+8su0elHE2uoQtJh6JAEW4KqliNLi7LDwgkoUmC8YBrsg92oR8V+Kr0pDuzZbclXM5tyUMjQ0IeGUqS8H/Z4Wt7cxnShr7r9J+XPlXI/wpJTMm3nrpKRJjRUwfCvcUFtw5P8Qt9qJ8EySGbaDWMrQiXnQCrb0tLc6CgtpXUCr3XAj/CklHhfVWZWeEyll4jikuDei2dBKDveBOPkkmBaNr6VFQCePI7Lm9do/PS6OI93Mvl5VnOj1lKWJe2wvk8D0tfPkf4UjWzbRnQKZgsnFvJH+FGYp2PTPbX198ds6B8tW6xLzhD0tZVFPV0JTG3UJjbp5RTeEzzap20Ee/S2npHAF8q+tv+Zjr/70ycfI/2TQon305HukNqCICUWZ2Mu2im7x4xng0knuUef/9YObbiS0Thf3+KsVfrXUJjbqEkIZIl2RLwo/jUo4fLC8XMyvuNuoTG3UJjbqExt1CY290mNuoTG3UJjbqExt1CY26hMbdQmNuoTG3UJjbqExt1CY26hMbdQmNuoTEwAD++tJ33qoFjXoIfYRCgAaPRBhqSGVEKStUTE7G6EUsS9zs/juveeCDR6IMNSQyohSVqiYnY3QiliXudn8j4ofuDSupNfIabi2cMLa8b64dqI908Zpu+KCRQtxvzL9qDocRyaFzkbPqgcsyGz6oHLMhs+qByzIbPqvfP01z5nX3SayY1Ud53qBvhWqO871A3wrVHeeHmuPJYRyAAAAAAh387F6FDg2al8IS+uP4oOlpaCsZbRMtomW0TLaFK1r12y4+Oznp/1iuuWlLbn93R+7Xfhk/7KcPYZpCx4qq/lhf6EypMDcm977Ucgjl6Jem0PsrLCA1leCRh3jChMSOFPZQ1umSkAxYhh59pgitYH0NoXJfWuUzVKj761ymapUffWuUzVKj761kjZ4mPSCrWIzCcTl1ufdH5eIuBJ0OfmEY8qlH1uaXGVtApac4p0R2UnU2281ZfPZ2Xd8yZ9inwr5W8Ie2w3BvaqrqOTHJmQpGgHG6ddU/luYD1W+tvWfypizMK46tDcek1nr8iCTwsLZZzD70Fa2scu2504ELxD8eZOrQImIAn7Jg65t9g56V/VMnxQ8Fg2CTQ+qxg0dgchT+/QuaeEBozXuW7KTXgzlJRodx37+sXuE55cOGvgxjaqzi9brpyXYygoDGH/kyGM+daxYiKKsmv3ZZjG+UEFE+Ue6IMdcjY/ajLIycWo/IK5E7vcGpF1ggeDnCO5xEUjWMBVFn9xjyqgnnW1GDIY6d1RjzrcWVCBM2xQi+AHL2hjBFKQ4vak8aTB56whXNs8LPI0CH1nq8Xv2hCniJwm4RTh9k3W4YWgQwsg5PuIRal3YGxtnx27nDT4icSpYQaviMvrQ68RNV72oLEOXAeB7C5cB4HsLlwHgewuXAeB7DEJQU2MaEdfTg+2n59Drw1e7I4bTL8/nCatMZq1ESZjgbSwulrrUtrHZ9A6LRvZvHrJnVfx9EJBEL3TSIVCCz3tQUPVyBckPLQ9Q983hvcaB9WLstR4dNJWubORwYOp6OXAA14Ktifi/6wR60T69LidwbNXVSa3tCcM7MgbigIgk+A+WhuI+PqPSbx3fbNVK/8MPZX113SCKOuvg2Lhs4m/uqLDw+0pIXGX5DVNgiqWOg5S2Zmj9KEtDYyOVVsaSCevL5i/4tOAUDT61V/38F8tGFb4bEDpX3ZF6kYlnmvfANYZvmWGQa+9uk1BzM8RI7mNKgW7ExrSldC/I4J+Sn+v3SNXIpfuqI4ZFkZ4mSGz6KI5dbJkqRF0Bhxj35wgZG7oAsA0F7gQTXXHbYIh+7zZApiazvxtnBBMXGlWwhf4bxt5jhqqOjjSUbST7cAAJWu1+g8fWGCsV6tlYLkRbNKDZeg8xznIIS22WJxqFxRCZ3RpVllzP+rQfK+xpBJG7803AqtRo9GKGcdR/KKDilnFv4FUuPAu/KCo1coLIcMnHXzf+el5Hhssttb55YhmcfWgjEVbhW+J0R+LWv/5sWhkoM1J23koetVNLOHXNEZEI4fabTlyPFcQpNQf0Q0ndMFDqvEcXZVQKdraWqVsLfNycttyCkH75uGXnCiSm0Ak9T2IugCn6yDuAnUq+1/7Y66CjiO0XRp9DAKDftpX5kOE2uDRch7A7BsmX8SUQ9hHfrFozxSE9pLLIR70qYocEgbF2l3vlZxXm32ItVOGOQKDeCnxD2s1BjXQQHOBK0fbCJMZqX68cUNHb8oEdDQUAIJyiHkkyQCpdFlZWI5zlRnZOAn5gN0iHdaZ/n/2VV00p2L7N4+sZN3Jb376NENrCJJ9iRQGf7xkiwasn3rak2fNgWNpKaG0BB5gH+Ts6anQ8iEtR7joPCcXMhT2d7EZZjhW0K71sMLcmBf7N2wfaoTrmnAwgOBcOhG9ipMvco9GNzXN8Y8E4yVHWvNEYUOt5TxEIb4RulWVjfzsQsRGGNFDmF+BVcnCZsHm3IJbs2GRl+pC5CkXiAofHahJOPj/gTAlBH1rdyLkaKfj7gRn0gbymQROSh4UeHw7MzvN+riwLEAAM/IDTxGqjRN+sA938mrKzzE2rc99NVXMnlFMJ7vqfRnqVnCtDnKx4HSREqq/b18p10mMLIAODmS1v/rYZdyFBR3HjvoAq1EhHYTpJnyij0LplLNf36a/8XZ8+Fq7NBVeS10wKMWP9H2JfVjLreBsF1iwB7vAAErJsjMl2N0vjxgFoRyT0Hk+NNtAXpfBQKBgstri9AWLgipGyit7AiX6BUbCuSe8ydI7M2TglJZrSx8/NXdcQFMIZCQQ3n9n7iLiSZM2Q5H9qBqKzo1VKuViml6+3sDi/mnq8615uguuStASuvFGxXLlPkwZyKrn8m2aDdQ8LLn5LeqBT7rIxNHN2I7c8+dQB4Ik+DxDVDGeCOMuom2xk5PmbIqVagAE3sbcKErmn/TlDn1NyZiDKmazNQmq4brAcKVgdNIBTRJ5opZYbWr5hMyO+QTT/z8n3HQe/a/cp/Ii+UBqERc2R1S/3mz6ZGA+iQyYPsFTT2DZjLlbOQ65t5EYFjx0rTzK2A9LUuV4J2pC6mhz8h0k9CxSpBTm2gIADYBgKcAQxh33oH4Yv6oW92AXkNqmOOmClrQrAlIipIgAHfxjjD0fzsAuycQpvw5BT+OwqoP13+sCb7bjvlmKvQYSfmd8LLBI/cOMQ7TYWtm7RiQH03ViYbjT3IXn/E97vDIC1V8GoaGtl1lEtGHGQnpeLE6carTIaUmEoNb0e0/MsO8+SP4v0tmxfsGSJWFLpnWBns9VrUBsM0fN/rXHDiF0eDcFSFVPQ0fAAAJqZafsD4FmubzBCIdRLYvBAItlHFzXotKgEmO5YifvC+/yUKhYSdjOTiMiVLG0iPgn9NSDkrjBNcrIWFLqy2OhbeBigEzBykQ/880svc5HG1e6+weI4k5GvRXy8gigve1+h5CkkWvDQ/WtIf9ZK2OzaFvXjxMQxuq9um59Ns6ZWxJQBQA+jJdRswAAAaGIk3vMtQDwqSDvqPG/6by2RvrqnT9iKPwbYsQslKMDuz3E46WjLqpL4lfE6X38uY/8NFg3xZGJZzPtbDzMxCoIskO8EHlV+w0MnAhyK87xRDpAtUgZwAHwd22RNVLHXrhl90hpEAAAAAJAWb/g14zEyxXPXQ8++waw+p7565QtQ6wwJiD1Zcj4lxhwr0QbeV8aqR7ojyyEp/HddQqSz6E+3FDI7I+9NAffBsD+oWeBqnJc+dcnPxwQOf7aO8hHK9gABPxHOFGYhnarEc4UZbaK5eE36jtrG+p+lCUnMLP4ptEnV67QnvzNh4Yn0fW/lncWvA/WcS9plUkIBoCEbRODumFcA5Wg4rZs8AA4vZq204piaUDwkojnCjMQztViOcKMts7Ec4o0gyq70cQIsqgF+oWcKYAAAqm3xqxuQ1dXDzyxbOopTR3ZQuHAAAAHAd5CGWEDC4Oe4bAdPGrvxaiygGyFAalqbB/MG3tv1AAAXGXU4AAAAAAAAAAAAAAAAAAAAAAA==";

function demoHistory(): ChatMessage[] {
  const lines: [number, string, string, number][] = [
    [2, "Maya", "Evening everyone! Anyone up for a round later?", 34],
    [5, "Jonas", "Count me in. Give me twenty minutes to finish dinner.", 31],
    [7, "Priya", "I'm in too. Same squads as last week?", 29],
    [SELF_SESSION, "Zoe", "Sounds good. I'll open <b>Squad A</b> once we're all here.", 27],
    [
      2,
      "Maya",
      `Perfect. Here are the notes from last time: <a href="https://example.org/notes">example.org/notes</a>`,
      12,
    ],
    [2, "Maya", "Also: new mics sound great, thanks for the tips!", 11],
    [5, "Jonas", "Photo from the lake trip: https://images.example.org/lake.png", 9],
    [5, "Jonas", "Back. Who's hosting?", 2],
  ];
  return lines.map(([session, name, body, minutesAgo], index) => ({
    id: `demo-${String(index)}`,
    conversation: { kind: "channel", channelId: 1 },
    senderName: name,
    senderCertHash: `${name.toLowerCase()}hash`,
    senderSession: session,
    own: session === SELF_SESSION,
    sentAt: new Date(Date.now() - minutesAgo * 60_000).toISOString(),
    body,
    dismissedPreviews: [],
    syncedFrom: null,
    passedOn: false,
    editedAt: null,
    deletedAt: null,
    quoteKeys: [],
    pending: null,
    reported: null,
    reactions: [],
    file: null,
  }));
}

function person(session: number, name: string, channelId: number, certHash: string | null): User {
  return {
    session,
    channelId,
    name,
    certHash,
    registered: certHash !== null,
    selfMute: false,
    selfDeaf: false,
    serverMute: false,
    serverDeaf: false,
    suppressed: false,
    prioritySpeaker: false,
    recording: false,
    listeningChannelIds: [],
    hasAvatar: false,
    avatarHash: null,
    hasComment: false,
    volume: 100,
    localMute: false,
    shareVolume: 100,
    isMumcord: false,
    mumcordFeatures: [],
    product: null,
    version: null,
    bot: null,
  };
}

/** Mumcord's own shortcuts, as the engine refuses them for global hotkeys. */
const MOCK_IN_APP_SHORTCUTS: Partial<Record<string, InAppShortcut>> = {
  "Ctrl+Shift+U": "memberColumn",
  "Ctrl+Shift+N": "notificationCentre",
  "Ctrl+K": "search",
  "Ctrl+F": "search",
  "Ctrl+W": "closeWindow",
};

/** The engine's canonical key form for the UI's key strings ("Ctrl+KeyA" → "Ctrl+A"). */
function mockHotkey(key: string): string {
  const parts = key.split("+");
  const main = parts.pop() ?? "";
  if (main === "" || /^(Control|Alt|Shift|Meta)(Left|Right)?$/.test(main)) {
    fail("invalidInput", "a key other than a modifier is required");
  }
  const single = /^(?:Key|Digit)(.)$/.exec(main);
  return [...parts, single ? single[1] : main].join("+");
}

/**
 * A stand-in for "Send to your phone": three patterns that look like QR codes but carry
 * nothing, and a code that differs from one start to the next like the real one does.
 */
function mockPhoneTransfer(nth: number): PhoneTransfer {
  const size = 29;
  const codes = [0, 1, 2].map((part) => ({
    size,
    rows: Array.from({ length: size }, (_, y) =>
      Array.from({ length: size }, (_, x) =>
        (x * 7 + y * 13 + ((x * y) % 5) + part * 3 + nth) % 3 === 0 ? "1" : "0",
      ).join(""),
    ),
  }));
  return {
    codes,
    code: String(41820735 + (nth - 1) * 1234567).slice(0, 8),
    totalParts: codes.length,
    secondsLeft: 120,
  };
}

function fail(code: ErrorCode, message: string): never {
  throw new EngineError(code, message);
}

/** Like the engine's stubs for commands that are in the contract but not built yet. */
function notImplemented(command: CommandName): never {
  fail("notImplemented", `${command} is not implemented yet`);
}

function conversationKey(c: Conversation): string {
  switch (c.kind) {
    case "channel":
      return `channel:${String(c.channelId)}`;
    case "private":
      return `private:${c.certHash}`;
    case "privateSession":
      return `session:${String(c.session)}`;
  }
}

/** The same rules as `parse_mumble_link` in the engine, through the UI's single parsing module. */
function parseLink(url: string): MumbleLink {
  return parseMumbleLink(url) ?? fail("invalidInput", "not a mumble:// link");
}

/** Length of each mic-test phase (recording, playback) in the mock. */
/**
 * What an admin is told about outdated companions (spec 18), for `?mockCompanions`: Mumbot with
 * a security update and an older relay.
 */
/** Applications with sound in the mock, for the "Never lower these apps" list (spec 28). */
const MOCK_RUNNING_APPS = [
  { name: "Dungeon Quest", program: "dungeonquest", playing: true },
  { name: "Spotify", program: "spotify", playing: true },
  { name: "Firefox", program: "firefox", playing: true },
  { name: "VLC media player", program: "vlc", playing: false },
];

const MOCK_COMPANION_UPDATES: CompanionUpdate[] = [
  {
    companion: "mumbot",
    state: "outdated",
    running: "0.4.1",
    latest: "0.6.1",
    security: false,
    releaseUrl: "https://github.com/Mumcord/mumbot/releases/tag/v0.6.1",
    hint: false,
    notice: true,
  },
  {
    companion: "mumpeer",
    state: "outdated",
    running: "0.3.1",
    latest: "0.3.2",
    security: false,
    releaseUrl: "https://github.com/Mumcord/mumpeer/releases/tag/v0.3.2",
    hint: false,
    notice: true,
  },
];

const MIC_TEST_PHASE_MS = 5000;

/** Fictional crash reports for screenshots of the crash UI (#568). */
const DEMO_CRASH_REPORTS: CrashReport[] = [
  {
    id: "crash-1794001864.txt",
    created: 1794001864,
    version: "0.7.1",
    kind: "signal",
    signal: "SIGSEGV",
    cause: "Mumcord was stopped by SIGSEGV",
    uploaded: false,
  },
  {
    id: "crash-1793830000.txt",
    created: 1793830000,
    version: "0.7.0",
    kind: "panic",
    signal: null,
    cause:
      "decoder returned no frame for a keyframe at crates/engine/src/screen_share/watch.rs:412",
    uploaded: true,
  },
];

export function createMockApi(options: MockOptions = {}): MockApi {
  const seed = options.seed ?? import.meta.env.VITE_MUMCORD_MOCK_SEED ?? "ready";
  const fresh = seed === "fresh" || seed === "demoFresh";
  const stress = seed === "stress";
  const demo = seed === "demo" || seed === "demoFresh" || stress;
  const crashReports: CrashReport[] = [
    ...(options.crashReports ?? (seed === "demo" ? DEMO_CRASH_REPORTS : [])),
  ];
  const crashSeen = new Set<string>();
  /** What the mock answered for each `mumble://` link in this run (issue #175). */
  const queryAnswers = new Map<string, MumbleLinkStats>();
  const serverVersion = options.serverVersion ?? "1.5.735";
  const maxListeners = options.maxListeners ?? 2;
  /** Listening volume per channel, remembered also while it is not listened to (FR-17.23). */
  const listenVolumes = new Map<number, number>();
  /** "Lower while my channel talks" per channel, remembered like the volume (FR-17.24). */
  const listenLowering = new Map<number, boolean>();
  const connectDelayMs = options.connectDelayMs ?? 0;

  /**
   * Fictional media data for the demo seeds (issue #163): a share from another person, a watch
   * party and a placeholder picture. The mock has no peer, so it cannot deliver frames; the media
   * views show this picture instead.
   */
  const mediaDemo: MockMediaDemo = demo
    ? {
        picture: DEMO_PHOTO,
        share: {
          session: 7,
          paused: false,
          sound: false,
          soundAvailable: false,
          soundMode: "none",
          soundApp: null,
          soundReason: null,
          soundChoice: null,
          kind: "window",
          title: null,
          elapsedMs: 126000,
          viewers: [1, 2, 5],
          blocked: null,
          relayReason: null,
        },
        party: {
          channelId: 1,
          videoId: "dQw4w9WgXcQ",
          playing: true,
          positionMs: 431000,
          participants: [1, 2, 5, 7, 9],
          lastAction: { session: 2, command: { kind: "seek", positionMs: 431000 } },
          joined: true,
          currentEntry: 0,
          skippedBy: null,
          host: 2,
          playlist: [
            { id: 1, videoId: "tk1a2b3c4d5", addedBy: 5, addedByName: "Jonas" },
            { id: 2, videoId: "pr7c8d9e0f1", addedBy: 7, addedByName: "Priya" },
            { id: 3, videoId: "pl4a5n6t7e8", addedBy: 9, addedByName: null },
          ],
          positions: [
            { session: 1, positionMs: 431000, ageMs: 900, playing: true, buffering: false },
            { session: 2, positionMs: 431000, ageMs: 700, playing: true, buffering: false },
            { session: 5, positionMs: 431000, ageMs: 400, playing: true, buffering: true },
          ],
          history: [
            { id: 0, videoId: "dQw4w9WgXcQ" },
            { id: 1, videoId: "tk1a2b3c4d5" },
          ],
        },
        quality: {
          quality: "1080p60",
          lowered: null,
          switched: null,
          width: 1920,
          height: 1080,
          fps: 60,
          kbps: 4230,
          encoder: { codec: "av1", gpu: "nvidia" },
          viewers: [
            { session: 1, fps: 60, struggling: false, slow: false, codec: "av1", path: "direct" },
            { session: 2, fps: 60, struggling: false, slow: false, codec: "av1", path: "relay" },
            { session: 5, fps: 20, struggling: true, slow: true, codec: "av1", path: "relay" },
          ],
          choice: { resolution: "1080", fps: "60", optimize: "balanced", uploadLimit: "auto" },
          fanout: { kind: "relay", limit: 20 },
        },
      }
    : { picture: "", share: null, party: null, quality: null };

  let encoderStatus: EncoderStatus = {
    checking: false,
    av1Hardware: null,
    vp9Hardware: null,
    av1SoftwareLimit: { height: 1080, fps: 30 },
    active: { codec: "av1", gpu: null },
    av1Skipped: null,
    softwareWarning: false,
  };
  const listeners = new Map<EventName, Set<(payload: never) => void>>();
  /** Private notes by session (FR-1.63); the engine keys them by certificate hash. */
  const notes = new Map<number, string>();
  /** Friends by certificate hash (FR-1.64); online state is derived from the snapshot. */
  const friends = new Map<string, { name: string; addedAt: string; lastSeenAt: string | null }>();
  let shownFriends = "[]";
  /** Held and sent requests per server (issue #141); memory only, dropped on disconnect. */
  const pmRequestsByServer = new Map<number, PmRequests>();
  let nextPmRequestId = 1;
  let acceptedConversations: AcceptedConversation[] = [];
  /** Blocked users of every own identity (issue #140). */
  let blockedUsers: BlockedUser[] = [];
  let nextBlockId = 1;
  let pmPrefs: PmConversationPrefs[] = [];

  function setPmPrefs(
    serverId: number,
    certHash: string,
    change: Partial<Omit<PmConversationPrefs, "serverId" | "certHash">>,
  ): void {
    const same = (p: PmConversationPrefs) => p.serverId === serverId && p.certHash === certHash;
    const old = pmPrefs.find(same) ?? {
      serverId,
      certHash,
      pinned: false,
      mutedUntil: null,
      mutedForever: false,
    };
    const next = { ...old, ...change };
    const kept = next.pinned || next.mutedUntil !== null || next.mutedForever;
    pmPrefs = [...pmPrefs.filter((p) => !same(p)), ...(kept ? [next] : [])];
    emit("pmConversationPrefsChanged", { prefs: pmPrefs });
  }
  // plugin repositories (spec 06): addresses under example.org work; a "bad" address fails.
  let repositories: RepositoryView[] = [];
  let platformSettings: PluginPlatformSettings = {
    blockHighRisk: false,
    relayDataEnabled: true,
    soundVolume: 70,
    soundMuted: false,
  };
  const sidePanelWidths = new Map<string, number>();
  let nextRepositoryId = 1;
  function previewRepository(url: string, expectedKey: string | null): RepositoryPreview {
    if (!url.startsWith("https://"))
      fail("invalidInput", "Repository addresses must start with https://");
    if (url.includes("bad"))
      fail("serverUnreachable", "The plugin list server could not be reached");
    if (expectedKey !== null && expectedKey.trim() !== "" && expectedKey.trim() !== "MOCKKEY") {
      fail("invalidInput", "The repository key doesn't match the expected key");
    }
    return {
      url,
      name: "Example repository",
      homepage: "https://example.org",
      contact: "plugins@example.org",
      fingerprint: "1CB49831E26E61AD",
      pluginCount: 3,
      notes: [],
    };
  }
  const failures = new Map<CommandName, ApiError>();
  // `?mockUpdate` on a demo seed: someone who chose "Notify only" while a new version is out,
  // for trying and photographing the updater.
  const mockUpdate = demo && new URLSearchParams(window.location.search).has("mockUpdate");
  // `?mockCompanions`: the user administers the first server, whose Mumbot and relay are
  // outdated, for trying and photographing the companion update notice (spec 18).
  const mockCompanions = new URLSearchParams(window.location.search).has("mockCompanions");
  const companionUpdates = new Map<number, CompanionUpdate[]>(
    mockCompanions ? [[1, MOCK_COMPANION_UPDATES]] : [],
  );
  const inspector = createMockInspector();
  // `?mockRemoteTalk`: a remote command holds push-to-talk, for photographing the "Remote"
  // marker (spec 23).
  const mockRemoteTalk = new URLSearchParams(window.location.search).has("mockRemoteTalk");
  // `?mockOtherAppsUnavailable`: a system that cannot lower other apps, for photographing the
  // "Not available" card (spec 28).
  const mockOtherAppsUnavailable = new URLSearchParams(window.location.search).has(
    "mockOtherAppsUnavailable",
  );
  // `?window=media-popout&kind=stage&plugin=<id>`: the stage pop-out page of that plugin.
  const popoutQuery = new URLSearchParams(
    typeof window === "undefined" ? "" : window.location.search,
  );
  const popouts = createMockPopouts(
    (state) => {
      emit("mediaPopoutChanged", { state });
    },
    popoutQuery.get("kind") === "stage" ? popoutQuery.get("plugin") : null,
  );
  const updater = createMockUpdater({
    demo,
    startupCheck: mockUpdate,
    settings: () => settings,
    emit: (status, prompt) => {
      emit("updateStatusChanged", { status, prompt });
    },
  });
  // `?mockMumblePlugins=<variant>`: Mumble plugins allowed, with the list of that variant, for
  // trying and photographing the "Mumble plugins" group (spec 19).
  const mumblePluginsSeed = mumblePluginsVariant(
    typeof window === "undefined" ? "" : window.location.search,
  );
  const mumblePlugins = createMockMumblePlugins({
    variant: mumblePluginsSeed,
    allowed: () => settings.mumblePluginsAllowed,
    changed: () => {
      emit("mumblePluginsChanged", {});
    },
  });
  // `?mockPositional[=noGame]`: positional audio on, with a game and people around you (or
  // without a game), for trying and photographing the viewer (spec 25).
  const positionalSeed = positionalVariant(
    typeof window === "undefined" ? "" : window.location.search,
  );
  const positional = createMockPositional({
    variant: positionalSeed,
    settings: () => settings.positional,
    talk: (session) => {
      emit("talkStateChanged", {
        serverId: voiceServerId ?? currentServerId,
        session,
        talking: true,
      });
    },
  });
  let inspectorView: InspectorView | null = null;
  let windowLook: WindowLook | null = null;
  const certPrompts = new Map<number, string | null>();

  // Identities are added one by one; the first one is the default (issue #148).
  let phoneTransfers = 0;
  let identities: Identity[] = fresh
    ? []
    : [
        {
          id: 1,
          label: "Default",
          name: "Zoe",
          certHash: mockCertHash("zoe"),
          addedAt: "2026-03-12T09:00:00.000Z",
          isDefault: true,
          serverIds: [],
        },
      ];
  let nextIdentityId = identities.length + 1;
  let settings: Settings = {
    ...DEFAULT_SETTINGS,
    wizardCompleted: !fresh,
    // The seeds with a finished setup stand for someone who already answered "Help improve
    // Mumcord" (#908), so the one-time question does not cover every mocked screen.
    telemetryAsked: !fresh,
    // Both only exist for someone who allowed update checks.
    ...(mockUpdate || mockCompanions ? { updateCheck: "yes" } : {}),
    mumblePluginsAllowed: mumblePluginsSeed !== null,
    ...(positionalSeed === null ? {} : { positional: MOCK_POSITIONAL_SETTINGS }),
    // The demo plays an imported pack with two own sounds, as in the mockup of #1113.
    ...(demo
      ? {
          soundTheme: "rich",
          notificationVolume: 80,
          soundPack: DEMO_PACK.id,
          customSounds: DEMO_CUSTOM_SOUNDS,
        }
      : {}),
  };
  const soundPacks = createMockSoundPacks({
    demo,
    invalid:
      soundPacksVariant(typeof window === "undefined" ? "" : window.location.search) === "invalid",
    sound: () => settings,
    setSound: (patch) => {
      settings = { ...settings, ...patch };
    },
  });
  // The command line and D-Bus are ready exactly while remote control is allowed; the mock never
  // fails them.
  const remoteControlState = (): RemoteControlState => ({
    commandLineReady: settings.remoteControl,
    dbusReady: settings.remoteControl,
    talkHeld: mockRemoteTalk,
  });
  // The demo shows the targets of the whisper mockup (issue #67); tests start without any.
  let whisperTargets: WhisperTarget[] = demo
    ? [
        {
          id: "demo-gaming",
          name: "Gaming + sub-channels",
          receivers: {
            kind: "channel",
            path: ["Gaming"],
            children: true,
            links: false,
            group: null,
          },
          hotkey: "F9",
        },
        {
          id: "demo-people",
          name: "Maya and Priya",
          receivers: { kind: "people", names: ["Maya", "Priya"] },
          hotkey: "F10",
        },
        {
          id: "demo-music",
          name: "Music Room",
          receivers: {
            kind: "channel",
            path: ["Music Room"],
            children: false,
            links: false,
            group: null,
          },
          hotkey: null,
        },
      ]
    : [];
  let whisperKeysUnavailable = false;
  const whisperSetup = (): WhisperSetup => ({
    targets: whisperTargets,
    keysUnavailable: whisperKeysUnavailable ? "waylandPortal" : null,
    failedKeys: [],
  });
  // Game plugins (spec 19 section 16); `?mockGamePlugins=states` shows every state.
  const gamePlugins = createMockGamePlugins(
    gamePluginsVariant(typeof window === "undefined" ? "" : window.location.search),
  );
  let defaultAvatar: string | null = demo ? demoAvatar("#14b8a6", "#3b82f6") : null;
  let servers: SavedServer[] = fresh
    ? []
    : demo
      ? DEMO_SERVERS.map(([label, address], index) => ({
          id: index + 1,
          label,
          address,
          port: 64738,
          username: "Zoe",
          hasPassword: false,
          saveHistory: true,
          ...NEW_SERVER_FLAGS,
        }))
      : [
          {
            id: 1,
            label: "Local test server",
            address: "localhost",
            port: 64738,
            username: "Zoe",
            hasPassword: false,
            saveHistory: true,
            ...NEW_SERVER_FLAGS,
          },
        ];
  let nextServerId = servers.length + 1;
  let nextMessageId = 1;
  let linkHandler = false;
  // Like the engine (FR-2.1): one session per connected server, voice on at most one of them.
  const sessions = new Map<number, MockSession>();
  // Server the running command or control addresses; every entry point sets it first.
  let currentServerId = 0;
  // Server the mock controls act on: the last one that connected, or `focusServer`.
  let focusedServerId = 0;
  let voiceServerId: number | null = null;
  let connectionStats: ConnectionStats = { ...DEFAULT_CONNECTION_STATS };
  let micTimer: ReturnType<typeof setInterval> | undefined;
  let micPhaseTimer: ReturnType<typeof setTimeout> | undefined;
  const requiredPasswords = new Map<number, string>();
  const savedPasswords = new Map<number, string>();
  const channelTokens = new Map<number, MockChannelToken[]>();
  // Channel audio profiles (issue #171) by server, then channel id; and the one in effect.
  const channelAudio = new Map<number, Map<number, ChannelAudioProfile>>();
  let activeAudio: ActiveAudioProfile | null = null;
  let pendingConnect: { serverId: number; channelPath: string[] | null } | null = null;
  let muteBeforeDeaf = false;
  // Like Rust: the frame mute state a later window reads.
  const frameMute = { all: false, plugins: new Set<string>() };
  function applyFrameMute(plugin: string | null, muted: boolean): void {
    if (plugin === null) frameMute.all = muted;
    else if (muted) frameMute.plugins.add(plugin);
    else frameMute.plugins.delete(plugin);
  }
  // Like the engine (QA.7): the forced read-only state of a fresh connect, and the user's last
  // own mute/deafen choice while joined for voice, which a join restores.
  let ownVoice = { mute: false, deaf: false };
  let windowFocused = true;
  let dnd: DndState = {
    manual: false,
    followSystem: true,
    system: { desktop: "KDE Plasma", on: false },
  };
  const dndActive = () => dnd.manual || (dnd.followSystem && dnd.system.on === true);
  // Read aloud (spec 22): the mock always has a speech service with three voices. Each line
  // "speaks" for a while, so the chat shows the pill and the waiting lines (section 5.3).
  const MOCK_SPEAK_MS = 20_000;
  let reading: { speaking: boolean; id: string | null; waiting: (string | null)[] } = {
    speaking: false,
    id: null,
    waiting: [],
  };
  let readingTimer: ReturnType<typeof setTimeout> | undefined;
  const readAloudStatus = (): ReadAloudStatus => ({
    availability: "available",
    silenced: settings.readAloud.enabled && dndActive() ? "doNotDisturb" : null,
    speaking: reading.id,
    waiting: reading.waiting,
  });
  const nextReading = (): void => {
    clearTimeout(readingTimer);
    const [next, ...rest] = reading.waiting;
    reading =
      next === undefined
        ? { speaking: false, id: null, waiting: [] }
        : { speaking: true, id: next, waiting: rest };
    if (reading.speaking) readingTimer = setTimeout(nextReading, MOCK_SPEAK_MS);
    emit("readAloudChanged", { status: readAloudStatus() });
  };
  const sayMock = (id: string | null): boolean => {
    if (!settings.readAloud.enabled || dndActive()) return false;
    reading = { ...reading, waiting: [...reading.waiting, id].slice(-5) };
    if (reading.speaking) emit("readAloudChanged", { status: readAloudStatus() });
    else nextReading();
    return true;
  };
  const setDnd = (next: DndState) => {
    dnd = next;
    emit("dndChanged", { state: dnd });
    emit("readAloudChanged", { status: readAloudStatus() });
    return Promise.resolve(dnd);
  };
  let ingameOverlay: InGameOverlayState = {
    supported: true,
    explanationKey: null,
    mode: "off",
    openglLaunchOption: null,
    games: [],
    known: [],
    running: [],
  };
  const setIngameOverlay = (next: InGameOverlayState) => {
    ingameOverlay = next;
    emit("inGameOverlayChanged", { state: ingameOverlay });
    return Promise.resolve(ingameOverlay);
  };
  const effectOf = (entry: GameOverlayEntry): InGameOverlayState["games"][number]["effective"] => {
    if (ingameOverlay.mode === "off") return "globalOff";
    if (entry.blocklist && !entry.riskConfirmed) return "blocked";
    if (entry.enabled === false) return "gameOff";
    if (entry.enabled === null && entry.blocklist) return "blocked";
    return "show";
  };
  const sameKey = (a: GameKey, b: GameKey) =>
    a.kind === b.kind &&
    (a.kind === "steam"
      ? a.value === (b as { value: number }).value
      : a.value.toLowerCase() === (b as { value: string }).value.toLowerCase());
  const desktopNotices: MessageNotice[] = [];
  const activityNotices: ActivityNotice[] = [];
  const messageSounds: ("message" | "mention")[] = [];
  const rejoinOffers = new Map<number, string[]>();
  // History per server id, keyed by conversation.
  // `?mockEdits`: the Lobby of the first server ends with an edited message, a deleted one with a
  // reply to it, an edit and a deletion that were not sent yet, and a message hidden and one
  // marked by a change someone else's history passed on, for trying and photographing spec 21.
  const mockEdits = new URLSearchParams(window.location.search).has("mockEdits");
  const seededLobby = [...(demo ? demoHistory() : []), ...(mockEdits ? demoChanges() : [])];
  const history = new Map<number, Map<string, ChatMessage[]>>(
    seededLobby.length > 0
      ? [[1, new Map([[conversationKey({ kind: "channel", channelId: 1 }), seededLobby]])]]
      : [],
  );
  // When "Clear history" last ran (issue #119): per server and channel, per server, or for all.
  const clearedAt = new Map<string, string>();
  const clearedKey = (serverId: number | null, channelId: number | null) =>
    `${String(serverId)}:${String(channelId)}`;

  function dispatch<K extends EventName>(event: K, payload: EventPayloads[K]): void {
    const set = listeners.get(event);
    if (!set) return;
    for (const handler of set) (handler as (p: EventPayloads[K]) => void)(payload);
  }

  /** Friends as the engine reports them: online first, then by name. */
  function friendViews(): Friend[] {
    const live = [...sessions.values()].flatMap((s) =>
      s.state.state === "connected" && s.snapshot ? [s.snapshot] : [],
    );
    const views = [...friends].map(([certHash, f]): Friend => {
      let user: User | undefined;
      let server: ServerSnapshot | undefined;
      for (const snap of live) {
        user = snap.users.find((u) => u.certHash === certHash && u.session !== SELF_SESSION);
        server = snap;
        if (user) break;
      }
      return {
        certHash,
        name: user?.name ?? f.name,
        addedAt: f.addedAt,
        lastSeenAt: f.lastSeenAt,
        online:
          user && server
            ? { serverId: server.serverId, session: user.session, channelId: user.channelId }
            : null,
      };
    });
    return views.sort(
      (a, b) =>
        Number(b.online !== null) - Number(a.online !== null) ||
        a.name.toLowerCase().localeCompare(b.name.toLowerCase()),
    );
  }

  /** Like the engine, emits `friendsChanged` after any event that changes the list. */
  function refreshFriends(): void {
    const now = new Date().toISOString();
    const before = new Map(
      (JSON.parse(shownFriends) as Friend[]).map((f) => [f.certHash, f.online !== null]),
    );
    const views = friendViews();
    for (const view of views) {
      const friend = friends.get(view.certHash);
      if (!friend) continue;
      if (before.get(view.certHash) === true && view.online === null) friend.lastSeenAt = now;
      if (view.online !== null) friend.name = view.name;
    }
    const next = JSON.stringify(friendViews());
    if (next === shownFriends) return;
    shownFriends = next;
    dispatch("friendsChanged", { friends: JSON.parse(next) as Friend[] });
  }

  // The first server announces a trusted relay; in the demo the second one's relay changed.
  const relays = new Map<number, RelayInfo>(
    fresh
      ? []
      : [
          [1, MOCK_RELAY],
          ...(demo
            ? [[2, { ...MOCK_RELAY, status: { kind: "untrusted", keptBlocked: false } }] as const]
            : []),
        ],
  );

  function relayOf(serverId: number): RelayInfo {
    return relays.get(serverId) ?? NO_RELAY;
  }

  /** Why the relay can't be used on the server, `null` when it can (as the engine decides). */
  function relayUnavailable(serverId: number): RelayUnavailable | null {
    const status = relayOf(serverId).status;
    switch (status.kind) {
      case "available":
        return null;
      case "none":
        return { kind: "noRelay" };
      case "unavailable":
        return status.reason;
      default:
        return { kind: status.kind };
    }
  }

  /** What blocks P2P features on the server, like the engine's plan (spec 04, FR-4.3 – FR-4.5). */
  function shareStartBlock(serverId: number): ShareStartBlock | null {
    const mode = requireServer(serverId).p2pModeOverride ?? settings.p2pMode;
    const relayReason = relayUnavailable(serverId);
    const direct = mode !== "relayOnly" && settings.allowDirectConnections !== "no";
    const relay = mode !== "directOnly" && relayReason === null;
    if (mode === "off") return { blocked: "p2pOff", relayReason: null };
    if (mode === "relayOnly" && relayReason !== null) {
      return { blocked: "relayUnavailable", relayReason };
    }
    return direct || relay ? null : { blocked: "consentOff", relayReason: null };
  }

  // Server menu entries (spec 24): `?mockContextActions` gives every connection the entries of
  // the spec's test script, for trying and photographing the menus.
  const mockContextActions = new URLSearchParams(window.location.search).has("mockContextActions");
  const contextActions = new Map<number, readonly ContextAction[]>();
  const contextActionClicks: { serverId: number; key: number; target: ContextActionTarget }[] = [];
  function setContextActions(serverId: number, actions: readonly ContextAction[]): void {
    contextActions.set(serverId, actions);
    emit("contextActionsChanged", { serverId, actions: [...actions] });
  }
  function triggerContextAction(
    serverId: number,
    key: number,
    target: ContextActionTarget,
  ): ContextActionResult {
    if (sessions.get(serverId)?.state.state !== "connected") return "notConnected";
    const place = target.kind === "person" ? "user" : target.kind;
    const action = contextActions.get(serverId)?.find((a) => a.key === key);
    if (action?.[place] !== true) return "gone";
    contextActionClicks.push({ serverId, key, target });
    replyAsServer(serverId, `Context action "${action.label}" received`);
    return "sent";
  }

  /** The conversation open in the chat column per server (`conversationShown`). */
  const shownConversations = new Map<number, Conversation>();

  /**
   * Like a server script answering a click (spec 24 FR-24.22): a message without sender goes to
   * the open conversation, or to the root channel's chat when none is open.
   */
  function replyAsServer(serverId: number, text: string): void {
    if (serverId !== currentServerId) return;
    const message: ChatMessage = {
      id: String(nextMessageId++),
      conversation: shownConversations.get(serverId) ?? { kind: "channel", channelId: 0 },
      senderName: "",
      senderCertHash: null,
      senderSession: null,
      own: false,
      sentAt: new Date().toISOString(),
      body: text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;"),
      dismissedPreviews: [],
      syncedFrom: null,
      passedOn: false,
      editedAt: null,
      deletedAt: null,
      quoteKeys: [],
      pending: null,
      reported: null,
      reactions: [],
      file: null,
    };
    store(message);
    emitServer("messageReceived", { message });
  }

  function setRelay(serverId: number, info: RelayInfo): void {
    relays.set(serverId, info);
    emit("relayChanged", { serverId, info });
  }

  /** The camera rooms the tests and the demo set (spec 08); empty and closed otherwise. */
  const cameraRooms = new Map<number, CameraRoomView>();
  let ownCamera: CameraView | null = null;
  let forcedEchoReference: SystemEchoReferenceStatus | null = null;
  // Mirrors the engine's order (specs/20, FR-20.13); the mock's capture always works.
  function echoReferenceStatus(): SystemEchoReferenceStatus {
    if (forcedEchoReference !== null) return forcedEchoReference;
    if (!settings.echoCancellation)
      return { state: "unavailable", reason: "echo_cancellation_off" };
    if (settings.lowLatency) return { state: "unavailable", reason: "low_latency" };
    return { state: settings.systemEchoReference ? "active" : "off", reason: null };
  }
  const offCamera: CameraView = {
    serverId: 1,
    state: "off",
    error: null,
    broadcast: null,
    viewers: [],
  };
  function cameraRoomOf(serverId: number): CameraRoomView {
    return cameraRooms.get(serverId) ?? { serverId, open: false, videosHidden: false, tiles: [] };
  }
  function setCameraRoomView(view: CameraRoomView): void {
    cameraRooms.set(view.serverId, view);
    emit("cameraRoomChanged", { view });
  }

  let recordingTimer = 0;
  let recordingPerPerson = false;
  function emit<K extends EventName>(event: K, payload: EventPayloads[K]): void {
    dispatch(event, payload);
    if (
      event === "serverSynced" ||
      event === "userUpserted" ||
      event === "userRemoved" ||
      event === "connectionStateChanged"
    ) {
      refreshFriends();
    }
  }

  /** Emits an event of the server the running command or control addresses. */
  // Channel rules and groups (issues #251, #252): every channel inherits the Root rules of a
  // fresh standard server until the editor saves its own.
  const channelAcls = new Map<number, ChannelAclView>();
  function aclOf(channelId: number): ChannelAclView {
    const known = channelAcls.get(channelId);
    if (known) return known;
    const inherited = channelId !== 0;
    const fresh: ChannelAclView = withPasswordView({
      channelId,
      inheritAcls: true,
      groups: [
        {
          name: "admin",
          inherited,
          inherit: true,
          inheritable: true,
          add: inherited ? [] : [1],
          remove: [],
          inheritedMembers: inherited ? [1] : [],
        },
      ],
      rules: [
        {
          inherited,
          applyHere: true,
          applySubs: true,
          userId: null,
          group: "admin",
          grant: WRITE_BIT,
          deny: 0,
        },
        {
          inherited,
          applyHere: true,
          applySubs: true,
          userId: null,
          group: "auth",
          grant: MAKE_TEMP_BIT,
          deny: 0,
        },
      ],
      userNames: [{ id: 1, name: "Zoe" }],
      password: { kind: "none" },
    });
    channelAcls.set(channelId, fresh);
    return fresh;
  }

  /** A refused channel change, as the engine reports the server's answer (issue #250). */
  function refusedChannel(denial: DenialKind, permission: Right | null): ChannelResult {
    return { kind: "refused", denial, permission, reason: null };
  }

  function emitServer<K extends ServerEventName>(
    event: K,
    payload: Omit<EventPayloads[K], "serverId">,
  ): void {
    // The spread restores exactly the omitted key, which TS cannot see through the generic.
    emit(event, { ...payload, serverId: currentServerId } as EventPayloads[K]);
  }

  function on<K extends EventName>(
    event: K,
    handler: (payload: EventPayloads[K]) => void,
  ): Unsubscribe {
    let set = listeners.get(event);
    if (!set) {
      set = new Set();
      listeners.set(event, set);
    }
    const stored = handler as (payload: never) => void;
    set.add(stored);
    return () => {
      set.delete(stored);
    };
  }

  function session(): MockSession | undefined {
    return sessions.get(currentServerId);
  }

  /** Sets the connection state of the current server; a disconnect ends its session. */
  function setState(next: ConnectionState): void {
    if (next.state === "disconnected") {
      sessions.delete(currentServerId);
      pmRequestsByServer.delete(currentServerId);
      if (pendingConnect?.serverId === currentServerId) pendingConnect = null;
      if (voiceServerId === currentServerId) setVoiceServer(null);
    } else {
      sessions.set(currentServerId, { snapshot: session()?.snapshot ?? null, state: next });
    }
    emitServer("connectionStateChanged", { state: next });
    syncActiveAudio();
  }

  function pmRequestsOf(serverId: number): PmRequests {
    return pmRequestsByServer.get(serverId) ?? { incoming: [], sent: [] };
  }

  function setPmRequests(serverId: number, requests: PmRequests): void {
    pmRequestsByServer.set(serverId, requests);
    emit("pmRequestsChanged", { serverId, requests });
  }

  /** The mock connects every server with the default identity. */
  function ownCertHash(): string {
    return identities.find((identity) => identity.isDefault)?.certHash ?? "";
  }

  function acceptConversation(name: string, certHash: string | null): void {
    const own = ownCertHash();
    if (certHash === null) return;
    if (acceptedConversations.some((c) => c.ownCertHash === own && c.certHash === certHash)) return;
    acceptedConversations = [
      ...acceptedConversations,
      { ownCertHash: own, certHash, name, acceptedAt: new Date().toISOString() },
    ];
    emit("acceptedConversationsChanged", { conversations: acceptedConversations });
  }

  /** Whether a block of the mock's identity covers `user` on `serverId`, like the engine. */
  function isBlocked(serverId: number, user: Pick<User, "name" | "certHash">): boolean {
    const own = ownCertHash();
    return blockedUsers.some(
      (b) =>
        b.ownCertHash === own &&
        (b.certHash === null
          ? b.serverId === serverId && b.name.toLowerCase() === user.name.toLowerCase()
          : b.certHash === user.certHash),
    );
  }

  function addBlock(serverId: number, name: string, certHash: string | null): void {
    const own = ownCertHash();
    const same = (b: BlockedUser) =>
      b.ownCertHash === own &&
      (certHash === null
        ? b.certHash === null &&
          b.serverId === serverId &&
          b.name.toLowerCase() === name.toLowerCase()
        : b.certHash === certHash);
    if (!blockedUsers.some(same)) {
      const serverLabel = servers.find((s) => s.id === serverId)?.label ?? "";
      blockedUsers = [
        ...blockedUsers,
        {
          id: nextBlockId++,
          ownCertHash: own,
          certHash,
          name,
          serverId,
          serverLabel,
          blockedAt: new Date().toISOString(),
        },
      ].sort((a, b) => a.name.localeCompare(b.name));
    }
    for (const [id, requests] of pmRequestsByServer) {
      const incoming = requests.incoming.filter((r) => !isBlocked(id, r));
      if (incoming.length !== requests.incoming.length)
        setPmRequests(id, { ...requests, incoming });
    }
    emit("blockedUsersChanged", { users: blockedUsers });
  }

  function setSnapshot(snapshot: ServerSnapshot): void {
    const current = sessions.get(snapshot.serverId);
    if (current) current.snapshot = snapshot;
  }

  function setVoiceServer(serverId: number | null): void {
    if (voiceServerId === serverId) return;
    voiceServerId = serverId;
    emit("voiceServerChanged", { serverId });
    syncActiveAudio();
  }

  /**
   * Like the engine: the profile of the own channel is in effect on the server with the voice
   * pipeline, the voice server or else the earliest connected one.
   */
  function syncActiveAudio(): void {
    const serverId =
      voiceServerId ??
      [...sessions].find(([, s]) => s.state.state === "connected" && s.snapshot)?.[0] ??
      null;
    const snap = serverId === null ? null : sessions.get(serverId)?.snapshot;
    const self = snap?.users.find((u) => u.session === snap.selfSession);
    const profile =
      serverId !== null && self ? channelAudio.get(serverId)?.get(self.channelId) : undefined;
    const next =
      serverId !== null && self && profile
        ? { serverId, channelId: self.channelId, profile }
        : null;
    if (JSON.stringify(next) === JSON.stringify(activeAudio)) return;
    activeAudio = next;
    emit("activeAudioProfileChanged", { active: next });
  }

  function channelAudioEntries(serverId: number) {
    return [...(channelAudio.get(serverId) ?? new Map<number, ChannelAudioProfile>())]
      .sort(([a], [b]) => a - b)
      .map(([channelId, profile]) => ({ channelId, profile }));
  }

  /**
   * Like the engine (FR-2.2): voice moves to the current server; the previous voice server
   * stays connected but becomes read-only (muted + deafened) again.
   */
  function takeVoice(): void {
    const target = currentServerId;
    const previous = voiceServerId;
    if (previous !== null && previous !== target && sessions.get(previous)?.snapshot) {
      currentServerId = previous;
      setSnapshot({ ...requireSnapshot(), readOnly: true, rejoinChannelId: null });
      updateUser(SELF_SESSION, { selfMute: true, selfDeaf: true });
      currentServerId = target;
    }
    setSnapshot({ ...requireSnapshot(), readOnly: false, rejoinChannelId: null });
    setVoiceServer(target);
  }

  /** Addresses `serverId`'s session; fails like the engine if it is not connected. */
  function requireSession(serverId: number): ServerSnapshot {
    currentServerId = serverId;
    return requireSnapshot();
  }

  /** Addresses the server the mock controls act on. */
  function focused(): void {
    currentServerId = focusedServerId;
  }

  function requireServer(id: number): SavedServer {
    return servers.find((s) => s.id === id) ?? fail("notFound", `no saved server ${String(id)}`);
  }

  function requireSnapshot(): ServerSnapshot {
    return session()?.snapshot ?? fail("notConnected", "not connected");
  }

  /** Deterministic 40-character certificate hash, like the engine's SHA-1. */
  function mockCertHash(seed: string): string {
    let hash = "";
    for (let index = 0; hash.length < 40; index += 1) {
      hash += (seed + String(index))
        .split("")
        .reduce((sum, char) => sum + char.charCodeAt(0), 0)
        .toString(16)
        .padStart(2, "0");
    }
    return hash.slice(0, 40);
  }

  function orderedIdentities(): Identity[] {
    return [...identities].sort(
      (a, b) =>
        Number(b.isDefault) - Number(a.isDefault) ||
        a.addedAt.localeCompare(b.addedAt) ||
        a.id - b.id,
    );
  }

  function defaultIdentity(): Identity | null {
    return identities.find((i) => i.isDefault) ?? null;
  }

  function requireIdentity(id?: number): Identity {
    if (id === undefined) return defaultIdentity() ?? fail("notFound", "no identity yet");
    return identities.find((i) => i.id === id) ?? fail("notFound", `no identity ${String(id)}`);
  }

  function addIdentity(label: string, name: string, certHash: string): Identity {
    if (certHash !== "" && identities.some((i) => i.certHash === certHash))
      fail("duplicateIdentity", "this identity is already in the list");
    const identity: Identity = {
      id: nextIdentityId++,
      label,
      name,
      certHash,
      addedAt: new Date().toISOString(),
      isDefault: identities.length === 0,
      serverIds: [],
    };
    identities = [...identities, identity];
    return identity;
  }

  /** Removes an identity from the mock; the default passes to the oldest remaining one. */
  function removeIdentity(id: number): void {
    const removed = requireIdentity(id);
    if (identities.length <= 1) fail("invalidInput", "Mumcord needs at least one identity");
    identities = identities.filter((i) => i.id !== id);
    if (removed.isDefault) {
      const next = orderedIdentities()[0];
      if (next) identities = identities.map((i) => ({ ...i, isDefault: i.id === next.id }));
    }
    for (const server of servers) {
      if (server.identityId === id) setIdentityOfServer(server.id, null);
    }
  }

  /** Stores a server's identity and keeps the identities' `serverIds` in sync. */
  function setIdentityOfServer(serverId: number, identityId: number | null): SavedServer {
    const server = requireServer(serverId);
    if (identityId !== null) requireIdentity(identityId);
    const updated: SavedServer = { ...server, identityId };
    servers = servers.map((s) => (s.id === serverId ? updated : s));
    identities = identities.map((i) => ({
      ...i,
      serverIds:
        i.id === identityId
          ? [...new Set([...i.serverIds, serverId])]
          : i.serverIds.filter((s) => s !== serverId),
    }));
    return updated;
  }

  function requireChannel(id: number): ChannelInfo {
    return (
      requireSnapshot().channels.find((c) => c.id === id) ??
      fail("notFound", `no channel ${String(id)}`)
    );
  }

  const watchParties = new Map<number, WatchParty>();
  let nextPlaylistEntry = 1;

  function changeParty(serverId: number, party: WatchParty): void {
    watchParties.set(serverId, party);
    emit("watchPartyChanged", { serverId, party });
  }
  // Only the user's own share; other people's shares come from `mock.emit`.
  const ownShares = new Map<number, ScreenShare>();

  function changeOwnShare(serverId: number, share: ScreenShare | null): void {
    if (share === null) ownShares.delete(serverId);
    else ownShares.set(serverId, share);
    const shares = share === null ? [] : [share];
    if (mediaDemo.share !== null && serverId === 1 && share?.session !== mediaDemo.share.session) {
      shares.push(mediaDemo.share);
    }
    emit("screenSharesChanged", { serverId, shares });
  }

  function requireOwnShare(serverId: number): ScreenShare {
    return ownShares.get(serverId) ?? fail("notFound", "no screen share");
  }

  function requireUser(session: number): User {
    return (
      requireSnapshot().users.find((u) => u.session === session) ??
      fail("notFound", `no person ${String(session)}`)
    );
  }

  function updateUser(session: number, patch: Partial<User>): User {
    const snap = requireSnapshot();
    const updated = { ...requireUser(session), ...patch };
    snap.users = snap.users.map((u) => (u.session === session ? updated : u));
    emitServer("userUpserted", { user: updated });
    if (session === SELF_SESSION) syncActiveAudio();
    return updated;
  }

  function selfUser(): User {
    return requireUser(SELF_SESSION);
  }

  function listenedIds(snap: ServerSnapshot): number[] {
    return snap.listenedChannels.map((channel) => channel.channelId);
  }

  /** Channels the own user is a listener of: followed and listened ones share one listener. */
  function listenersOf(snap: ServerSnapshot): number[] {
    return [...new Set([...snap.followedChannelIds, ...listenedIds(snap)])];
  }

  function syncListeners(snap: ServerSnapshot): void {
    updateUser(SELF_SESSION, { listeningChannelIds: listenersOf(snap) });
  }

  /** Pretend size of the preview cache, freed by `previewCacheClear`. */
  let cachedPreviewBytes = 1_468_006;
  /** Pretend sizes of the other caches, freed by `cacheClear`. */
  let cachedWebKib = 188_416;
  let cachedTempKib = 352;
  // GIF favorites, most recently used first.
  let gifFavorites: string[] = [];
  let emojiUsage: EmojiUsage[] = [];
  let nextChipId = 1;
  /** Originals kept by `fullImageKeep`, by reference. */
  const fullImages = new Map<string, string>();
  const searchBots = new Map<
    number,
    {
      botName: string;
      lines: readonly { senderName: string; body: string; sentAt: string }[];
      delayMs: number;
      slow: boolean;
      silent: boolean;
    }
  >();
  const BOT_SESSION = 9000;
  const searchTerms = (query: string): string[] =>
    query
      .split(/\s+/u)
      .filter((w) => w.replace(/[\uD800-\uDBFF][\uDC00-\uDFFF]/gu, "_").length >= 3);
  const plainOf = (body: string): string =>
    body
      .replace(/<[^>]*>/gu, " ")
      .replace(/\s+/gu, " ")
      .trim();
  const refOf = (line: { senderName: string; body: string }): string => {
    let hash = 7;
    for (const c of `${line.senderName}\u0000${plainOf(line.body)}`) {
      hash = (hash * 31 + (c.codePointAt(0) ?? 0)) >>> 0;
    }
    return hash.toString(16).padStart(32, "0");
  };
  const matchesAll = (text: string, terms: readonly string[]): boolean =>
    terms.every((term) => text.toLowerCase().includes(term.toLowerCase()));
  const offeredHistory = new Map<
    number,
    { holderName: string; lines: readonly OfferedLine[]; botLimit: boolean }
  >();

  function serverHistory(serverId: number): Map<string, ChatMessage[]> {
    let map = history.get(serverId);
    if (!map) {
      map = new Map();
      history.set(serverId, map);
    }
    return map;
  }

  function store(message: ChatMessage): void {
    const snap = requireSnapshot();
    if (!requireServer(snap.serverId).saveHistory) return;
    const map = serverHistory(snap.serverId);
    const key = conversationKey(message.conversation);
    map.set(key, [...(map.get(key) ?? []), message]);
  }

  /** Stores a synced message at its time position, as the engine's store orders by time. */
  function storeByTime(message: ChatMessage): void {
    const snap = requireSnapshot();
    if (!requireServer(snap.serverId).saveHistory) return;
    const map = serverHistory(snap.serverId);
    const key = conversationKey(message.conversation);
    const list = [...(map.get(key) ?? [])];
    const time = Date.parse(message.sentAt);
    let at = list.length;
    while (at > 0 && Date.parse(list[at - 1]?.sentAt ?? "") > time) at -= 1;
    list.splice(at, 0, message);
    map.set(key, list);
  }

  function checkSize(html: string): void {
    const info = requireSnapshot().info;
    const limit = html.includes("<img") ? info.maxImageMessageLength : info.maxMessageLength;
    if (limit > 0 && html.length > limit) {
      fail("messageTooLarge", `message exceeds the server limit of ${String(limit)} characters`);
    }
  }

  function findChannelByPath(channels: ChannelInfo[], path: string[]): ChannelInfo | undefined {
    let current = channels.find((c) => c.parentId === null);
    for (const name of path) {
      const parentId = current?.id;
      current = channels.find((c) => c.parentId === parentId && c.name === name);
      if (!current) return undefined;
    }
    return current;
  }

  /** Voice state after a join: the remembered own choice. */
  function joinedVoice(): { selfMute: boolean; selfDeaf: boolean } {
    muteBeforeDeaf = ownVoice.deaf && ownVoice.mute;
    return { selfMute: ownVoice.mute || ownVoice.deaf, selfDeaf: ownVoice.deaf };
  }

  /** Applies an own mute/deafen toggle; only toggles while joined for voice are remembered. */
  function changeSelfVoice(change: { selfMute: boolean; selfDeaf?: boolean }): void {
    const remember = !requireSnapshot().readOnly;
    updateUser(SELF_SESSION, change);
    const self = selfUser();
    // Undeafening a read-only server turns voice on there (FR-1.14).
    if (!self.selfDeaf && !remember) takeVoice();
    if (remember) {
      ownVoice = {
        mute: self.selfDeaf ? muteBeforeDeaf : self.selfMute,
        deaf: self.selfDeaf,
      };
    }
  }

  function buildSnapshot(serverId: number, channelPath: string[] | null): ServerSnapshot {
    const channels = stress
      ? stressChannels(requireServer(serverId).label)
      : demo
        ? demoChannels(requireServer(serverId).label)
        : seedChannels();
    const target =
      (channelPath && findChannelByPath(channels, channelPath)) ??
      (stress ? findChannelByPath(channels, STRESS_SELF_CHANNEL_PATH) : undefined) ??
      channels[1];
    // Like the engine: a fresh connect lands read-only (muted + deafened), a link path joins.
    const readOnly = channelPath === null;
    // Like the engine: offered once, on the first fresh connect, if the channel still exists.
    const offerPath = rejoinOffers.get(serverId);
    rejoinOffers.delete(serverId);
    const offer = readOnly && offerPath ? findChannelByPath(channels, offerPath) : undefined;
    const self = {
      ...person(
        SELF_SESSION,
        requireServer(serverId).username,
        target?.id ?? 0,
        mockCertHash("zoe"),
      ),
      ...(readOnly ? { selfMute: true, selfDeaf: true } : joinedVoice()),
    };
    if (readOnly) muteBeforeDeaf = false;
    const anna = {
      ...person(2, "Anna", 1, "annahash"),
      hasComment: true,
      hasAvatar: true,
      avatarHash: "a1",
    };
    const carla = { ...person(4, "Carla", 2, "carlahash"), listeningChannelIds: [1] };
    const users = stress
      ? stressUsers(self, channels)
      : demo
        ? demoUsers(self)
        : [self, anna, person(3, "Ben", 1, null), carla];
    if (companionUpdates.has(serverId)) {
      const root = channels.find((channel) => channel.id === 0);
      if (root) root.permissions = { ...root.permissions, write: true };
      users.push({
        ...person(90, "RelayBot", 0, mockCertHash("relaybot")),
        isMumcord: true,
        product: "Mumbot",
        version: "0.4.1",
        bot: { voice: false, modules: ["history", "peer"] },
      });
    }
    const saved = requireServer(serverId);
    const info: ServerInfo = {
      version: serverVersion,
      followSupported: !serverVersion.startsWith("1.3") && !serverVersion.startsWith("1.2"),
      welcomeText: demo
        ? `Welcome to <b>${saved.label}</b>. Be kind and have fun!`
        : "Welcome to the <b>mock</b> server.",
      defaultChannelId: target?.id ?? null,
      maxMessageLength: 5000,
      maxImageMessageLength: 131072,
      allowHtml: true,
      release: null,
      os: "Linux",
      maxBandwidth: 128_000,
      maxUsers: 100,
      recordingAllowed: true,
      serverLabel: saved.label,
      serverAddress: saved.address,
      serverPort: saved.port,
      tlsFingerprint:
        "9F:2C:41:7A:B3:0E:D8:65:1C:AA:4B:F0:92:3D:77:E1:5A:08:C6:2F:B9:14:6E:D3:80:47:A5:1B:F2:69:CE:30",
      usersOnline: users.length,
      sessionId: SELF_SESSION,
      registered: true,
      currentChannelPermissions: 0x1 | 0x8 | 0x100,
      mumcordUsers: users.filter((user) => user.isMumcord).length,
      tlsTrusted: true,
      tlsIssuer: "CN=Example Root CA, O=Example Org",
      tlsValidFrom: "2026-03-01",
      tlsValidUntil: "2027-03-01",
      tlsCertificatePem:
        "-----BEGIN CERTIFICATE-----\nMIIBszCCAVmgAwIBAgIUExampleCertificateForTheMockServer\n-----END CERTIFICATE-----\n",
    };
    return {
      serverId,
      selfSession: SELF_SESSION,
      info,
      channels,
      users,
      followedChannelIds: [],
      listenedChannels: [],
      unread: [],
      readOnly,
      rejoinChannelId: offer?.id ?? null,
    };
  }

  function demoUsers(self: User): User[] {
    const withAvatar = (user: User): User => ({
      ...user,
      hasAvatar: true,
      avatarHash: `demo-${String(user.session)}`,
    });
    return [
      withAvatar(self),
      withAvatar({ ...person(2, "Maya", 1, "mayahash"), hasComment: true, isMumcord: true }),
      withAvatar({ ...person(5, "Jonas", 1, "jonashash"), isMumcord: true, recording: true }),
      withAvatar(person(7, "Priya", 1, "priyahash")),
      // A guest: "Register on server" has someone to offer it to, and the friend and profile
      // tests keep showing what a person without a certificate cannot do (issue #256).
      { ...person(3, "Ben", 1, null), registered: false, selfMute: true },
      { ...person(4, "Carla", 7, "carlahash"), listeningChannelIds: [1] },
      person(6, "Leo", 4, "leohash"),
      withAvatar(person(9, "Sam", 4, "samhash")),
      person(8, "Elif", 6, "elifhash"),
      withAvatar(person(11, "Nora", 6, "norahash")),
      person(12, "Tim", 6, "timhash"),
      withAvatar(person(13, "Ana", 6, "anahash")),
      person(14, "Kai", 6, "kaihash"),
      withAvatar(person(15, "Lena", 6, "lenahash")),
      { ...person(10, "Noah", 3, "noahhash"), selfMute: true, selfDeaf: true },
    ];
  }

  function finishConnect(serverId: number, channelPath: string[] | null): void {
    currentServerId = serverId;
    focusedServerId = serverId;
    const snapshot = buildSnapshot(serverId, channelPath);
    sessions.set(serverId, { snapshot, state: { state: "connected", serverId } });
    if (!snapshot.readOnly) takeVoice();
    // The real engine reports the channels received while syncing (FR-2.24).
    emitServer("syncProgress", { channels: snapshot.channels.length });
    setState({ state: "connected", serverId });
    emitServer("transportChanged", { transport: "udp" });
    emit("serverSynced", { snapshot: requireSnapshot() });
    if (mockContextActions) setContextActions(serverId, MOCK_CONTEXT_ACTIONS);
    // The demo seeds show the media views with the mock's own fictional data (issue #163).
    if (mediaDemo.share !== null) emitServer("screenSharesChanged", { shares: [mediaDemo.share] });
    if (mediaDemo.party !== null) emitServer("watchPartyChanged", { party: mediaDemo.party });
  }

  function proceedConnect(
    serverId: number,
    channelPath: string[] | null,
    password: string | null,
  ): void {
    currentServerId = serverId;
    const required = requiredPasswords.get(serverId);
    if (required !== undefined && (password ?? savedPasswords.get(serverId)) !== required) {
      setState({
        state: "disconnected",
        error: { code: "wrongPassword", message: "wrong password" },
      });
      return;
    }
    if (certPrompts.has(serverId)) {
      pendingConnect = { serverId, channelPath };
      emit("certTrustRequired", {
        serverId,
        fingerprint: MOCK_FINGERPRINT,
        previousFingerprint: certPrompts.get(serverId) ?? null,
      });
      return;
    }
    finishConnect(serverId, channelPath);
  }

  function later(fn: () => void): void {
    if (connectDelayMs === 0) fn();
    else setTimeout(fn, connectDelayMs);
  }

  function serverFields(
    input: ServerInput,
  ): Pick<SavedServer, "label" | "address" | "port" | "username"> {
    if (input.address.trim() === "") fail("invalidInput", "address is required");
    if (input.username.trim() === "") fail("invalidInput", "username is required");
    if (input.port === 0) fail("invalidInput", "port must be between 1 and 65535");
    return {
      label: input.label.trim() === "" ? input.address : input.label,
      address: input.address,
      port: input.port,
      username: input.username,
    };
  }

  function setUnread(conversation: Conversation, count: number): void {
    const snap = requireSnapshot();
    const key = conversationKey(conversation);
    snap.unread = [
      ...snap.unread.filter((u) => conversationKey(u.conversation) !== key),
      ...(count > 0 ? [{ conversation, count }] : []),
    ];
    emitServer("unreadChanged", { conversation, count });
  }

  function sendMessage(conversation: Conversation, html: string): ChatMessage {
    checkSize(html);
    const message: ChatMessage = {
      id: String(nextMessageId++),
      conversation,
      senderName: selfUser().name,
      senderCertHash: requireIdentity().certHash,
      senderSession: SELF_SESSION,
      own: true,
      sentAt: new Date().toISOString(),
      body: html,
      dismissedPreviews: [],
      syncedFrom: null,
      passedOn: false,
      editedAt: null,
      deletedAt: null,
      quoteKeys: [],
      pending: null,
      reported: null,
      reactions: [],
      file: null,
    };
    store(message);
    return message;
  }

  // Edited and deleted messages (spec 21), in memory: a change of a stored own message is
  // carried out at once while the server is connected and waits as a pending change otherwise.
  const EDIT_LIMIT_MS = 24 * 60 * 60 * 1000;
  /** The text other people still see, per message with a pending edit. */
  const pendingOriginals = new Map<string, string>();
  /** The text of a message hidden on a deletion someone else's history reported. */
  const hiddenTexts = new Map<string, string>();
  // What "Discard edit" brings back for the unsent edit of `demoChanges`, and what "Show
  // message" brings back for its hidden message.
  if (mockEdits) {
    pendingOriginals.set("demo-edit-waiting", "Evening! Did anyone look into the crahs yet?");
    hiddenTexts.set("demo-edit-hidden", "Who wants to test the new build tonight?");
  }

  /** The states of spec 21 after the demo history: see `mockEdits`. */
  function demoChanges(): ChatMessage[] {
    const lobby: Conversation = { kind: "channel", channelId: 1 };
    const secret = "Test login for the build box is zoe / correct-horse-7";
    const line = (
      id: string,
      session: number,
      name: string,
      body: string,
      secondsAgo: number,
      change: Partial<ChatMessage> = {},
    ): ChatMessage => ({
      id: `demo-edit-${id}`,
      conversation: lobby,
      senderName: name,
      senderCertHash: `${name.toLowerCase()}hash`,
      senderSession: session,
      own: session === SELF_SESSION,
      sentAt: new Date(Date.now() - secondsAgo * 1000).toISOString(),
      body,
      dismissedPreviews: [],
      syncedFrom: null,
      passedOn: false,
      editedAt: null,
      deletedAt: null,
      quoteKeys: [],
      pending: null,
      reported: null,
      reactions: [],
      file: null,
      ...change,
    });
    const soon = (secondsAgo: number) => new Date(Date.now() - secondsAgo * 1000).toISOString();
    return [
      line(
        "edited",
        2,
        demo ? "Maya" : "Anna",
        "Raid moves to Thursday 8 PM, not Wednesday.",
        100,
        {
          editedAt: soon(80),
        },
      ),
      line("deleted", SELF_SESSION, "Zoe", "", 70, {
        deletedAt: soon(40),
        quoteKeys: [mockQuoteKey(lobby, "Zoe", secret)],
      }),
      line(
        "reply",
        demo ? 5 : 4,
        demo ? "Jonas" : "Carla",
        `<blockquote><b>Zoe</b>: ${secret}</blockquote>Got it, thanks. I'll change it after the test.`,
        60,
      ),
      line("own", SELF_SESSION, "Zoe", "I'll bring the snacks.", 50),
      line(
        "waiting",
        SELF_SESSION,
        "Zoe",
        "Evening! Did anyone look into the crash from last night yet?",
        30,
        { pending: { kind: "edit", state: "waiting", error: null } },
      ),
      line("removing", SELF_SESSION, "Zoe", "", 20, {
        deletedAt: soon(10),
        pending: { kind: "delete", state: "waiting", error: null },
      }),
      // Changes someone else's history passed on, not confirmed by the author yet (FR-21.19).
      line("hidden", demo ? 5 : 4, demo ? "Jonas" : "Carla", "", 15, {
        deletedAt: soon(5),
        syncedFrom: null,
        passedOn: false,
        reported: { kind: "deletion", by: demo ? "Maya" : "Anna" },
      }),
      line("marked", 2, demo ? "Maya" : "Anna", "Meet in the Raid channel at nine.", 12, {
        reported: { kind: "edit", by: demo ? "Jonas" : "Carla" },
      }),
    ];
  }

  /** "Show message": a hidden message comes back with its text (FR-21.20). */
  function showReportedMessage(serverId: number, messageId: string): MessageChange {
    const message = findStoredMessage(messageId);
    const text = hiddenTexts.get(messageId);
    if (message.reported?.kind !== "deletion" || text === undefined) {
      fail("invalidInput", "the message is not hidden");
    }
    hiddenTexts.delete(messageId);
    return changeMessage(serverId, { ...message, body: text, deletedAt: null, reported: null });
  }

  /** A stand-in for the engine's quote key: 32 hex characters, the same for the same input. */
  function mockQuoteKey(conversation: Conversation, name: string, snippet: string): string {
    const part =
      conversation.kind === "channel" ? `channel:${String(conversation.channelId)}` : "private";
    const input = `${part}\0${name}\0${snippet}`;
    let key = "";
    for (let round = 0; key.length < 32; round += 1) {
      let hash = 0x811c9dc5 ^ round;
      for (let index = 0; index < input.length; index += 1) {
        hash = Math.imul(hash ^ input.charCodeAt(index), 0x01000193);
      }
      key += (hash >>> 0).toString(16).padStart(8, "0");
    }
    return key;
  }

  function findStoredMessage(messageId: string): ChatMessage {
    for (const conversations of history.values()) {
      for (const messages of conversations.values()) {
        const message = messages.find((m) => m.id === messageId);
        if (message) return message;
      }
    }
    return fail("notFound", "unknown message");
  }

  function requireOwnMessage(messageId: string): ChatMessage {
    const message = findStoredMessage(messageId);
    if (!message.own || message.senderCertHash === null) {
      fail("permissionDenied", "only own messages can be changed");
    }
    return message;
  }

  /** Replaces a stored message (never changed in place: the UI may hold the old object). */
  function changeMessage(serverId: number, next: ChatMessage, announce = true): MessageChange {
    for (const conversations of history.values()) {
      for (const [key, messages] of conversations) {
        if (messages.some((m) => m.id === next.id)) {
          conversations.set(
            key,
            messages.map((m) => (m.id === next.id ? next : m)),
          );
        }
      }
    }
    const change: MessageChange = {
      messageId: next.id,
      body: next.body,
      editedAt: next.editedAt,
      deletedAt: next.deletedAt,
      quoteKeys: next.quoteKeys,
      pending: next.pending,
      reported: next.reported,
    };
    if (announce) emit("messageChanged", { serverId, change });
    return change;
  }

  function withQuoteKey(message: ChatMessage, quoteSnippet: string | null): string[] {
    if (quoteSnippet === null) return message.quoteKeys;
    const key = mockQuoteKey(message.conversation, message.senderName, quoteSnippet);
    return message.quoteKeys.includes(key)
      ? message.quoteKeys
      : [...message.quoteKeys, key].slice(-8);
  }

  /** The own reaction (spec 27): one emoji, up to 20 per message and 10 per person. */
  function messageReact(
    serverId: number,
    messageId: string,
    emoji: string,
    add: boolean,
  ): Reaction[] {
    const message = findStoredMessage(messageId);
    if (message.deletedAt !== null) fail("invalidInput", "the message is deleted");
    if (emoji.trim() === "" || [...new Intl.Segmenter().segment(emoji)].length !== 1) {
      fail("invalidInput", "a reaction is exactly one emoji");
    }
    const others = message.reactions.filter((r) => r.emoji !== emoji);
    const chip = message.reactions.find((r) => r.emoji === emoji);
    if (add && !chip?.own) {
      if (chip === undefined && message.reactions.length >= 20) {
        fail("invalidInput", "this message already has 20 different reactions");
      }
      if (message.reactions.filter((r) => r.own).length >= 10) {
        fail("invalidInput", "up to 10 different reactions on one message");
      }
    }
    const reactors = (chip?.reactors ?? []).filter((r) => !r.own);
    const next: Reaction = {
      emoji,
      count: reactors.length + (add ? 1 : 0),
      own: add,
      reactors: add ? [{ name: selfUser().name, own: true }, ...reactors] : reactors,
      reporters: chip?.reporters ?? [],
    };
    const reactions =
      next.count === 0
        ? others
        : chip === undefined
          ? [...message.reactions, next]
          : message.reactions.map((r) => (r.emoji === emoji ? next : r));
    changeMessage(serverId, { ...message, reactions }, false);
    emit("reactionsChanged", { serverId, messageId, reactions });
    return reactions;
  }

  function editMessage(
    serverId: number,
    messageId: string,
    html: string,
    quoteSnippet: string | null,
  ): MessageChange {
    const message = requireOwnMessage(messageId);
    if (html.trim() === "") fail("invalidInput", "empty message");
    if (message.deletedAt !== null) fail("invalidInput", "the message is deleted");
    if (Date.now() - Date.parse(message.sentAt) >= EDIT_LIMIT_MS) {
      fail("invalidInput", "the message is too old to edit");
    }
    if (html === message.body) return changeMessage(serverId, message, false);
    if (changesGoOut(serverId)) {
      currentServerId = serverId;
      checkSize(html);
      return changeMessage(serverId, {
        ...message,
        body: html,
        editedAt: new Date().toISOString(),
        quoteKeys: withQuoteKey(message, quoteSnippet),
      });
    }
    const original = pendingOriginals.get(messageId) ?? message.body;
    if (html === original) {
      pendingOriginals.delete(messageId);
      return changeMessage(serverId, { ...message, body: original, pending: null });
    }
    pendingOriginals.set(messageId, original);
    return changeMessage(serverId, {
      ...message,
      body: html,
      pending: { kind: "edit", state: "waiting", error: null },
    });
  }

  function deleteMessage(
    serverId: number,
    messageId: string,
    quoteSnippet: string | null,
  ): MessageChange {
    const message = requireOwnMessage(messageId);
    if (message.deletedAt !== null) fail("invalidInput", "the message is deleted");
    pendingOriginals.delete(messageId);
    return changeMessage(serverId, {
      ...message,
      body: "",
      file: null,
      dismissedPreviews: [],
      deletedAt: new Date().toISOString(),
      quoteKeys: withQuoteKey(message, quoteSnippet),
      pending: changesGoOut(serverId) ? null : { kind: "delete", state: "waiting", error: null },
    });
  }

  function retryMessageChange(serverId: number, messageId: string): MessageChange {
    const message = requireOwnMessage(messageId);
    if (message.pending === null) fail("notFound", "no pending change");
    if (message.pending.state === "expired") {
      fail("invalidInput", "the message is too old to edit");
    }
    if (!changesGoOut(serverId)) fail("notConnected", "not connected");
    return sendPendingChange(serverId, message);
  }

  /** Whether a change reaches the others now; otherwise it is kept as pending. */
  function changesGoOut(serverId: number): boolean {
    return sessions.get(serverId)?.state.state === "connected";
  }

  function sendPendingChange(serverId: number, message: ChatMessage): MessageChange {
    pendingOriginals.delete(message.id);
    return changeMessage(serverId, {
      ...message,
      editedAt: message.pending?.kind === "edit" ? new Date().toISOString() : message.editedAt,
      pending: null,
    });
  }

  /** Like the engine once the connection is back: waiting changes go out without a click. */
  function sendWaitingChanges(serverId: number): void {
    const waiting = [...(history.get(serverId)?.values() ?? [])]
      .flat()
      .filter((message) => message.pending?.state === "waiting");
    for (const message of waiting) sendPendingChange(serverId, message);
  }

  function discardMessageChange(serverId: number, messageId: string): MessageChange {
    const message = requireOwnMessage(messageId);
    if (message.pending === null) fail("notFound", "no pending change");
    if (message.pending.kind === "delete") {
      fail("invalidInput", "a pending deletion cannot be discarded");
    }
    const original = pendingOriginals.get(messageId) ?? message.body;
    pendingOriginals.delete(messageId);
    return changeMessage(serverId, { ...message, body: original, pending: null });
  }

  // Import from the official Mumble client (issue #66).
  const mumble = options.mumble !== undefined ? options.mumble : demo ? DEMO_MUMBLE : null;
  let lastMumbleImport: { servers: number[]; identity: number | null } | null = null;

  function mumbleScan(): MumbleImportFound | null {
    if (mumble === null) return null;
    const known = new Set(servers.map((s) => `${s.address.toLowerCase()}:${String(s.port)}`));
    return {
      ...mumble,
      favourites: mumble.favourites.map((f) => ({
        ...f,
        duplicate: known.has(`${f.host.toLowerCase()}:${String(f.port)}`),
      })),
    };
  }

  function mumbleApply(
    request: Parameters<EngineCommands["mumbleImportApply"]>[0],
  ): MumbleImportDone {
    const found = mumbleScan();
    if (found === null) fail("notFound", "Mumble data not found");
    const cert = found.certificate;
    if (request.certificate && cert?.needsPassword === true) {
      if (request.certificatePassword !== DEMO_MUMBLE_CERT_PASSWORD)
        fail("wrongPassword", "the certificate could not be opened");
    }
    const done: MumbleImportDone = {
      added: [],
      skipped: [],
      passwordsSaved: 0,
      identity: null,
      identitySkipped: false,
      identityValidUntil: null,
    };
    if (request.certificate && cert) {
      if (cert.alreadyImported) done.identitySkipped = true;
      else {
        done.identity = addIdentity("Zoe", "Zoe", mockCertHash("mumble-import"));
        done.identityValidUntil = "2029-03-14T00:00:00Z";
      }
    }
    for (const f of found.favourites) {
      if (!request.favourites.some((k) => k.host === f.host && k.port === f.port)) continue;
      if (f.duplicate) {
        done.skipped.push(f.label);
        continue;
      }
      const hasPassword = request.passwords && f.hasPassword;
      const server: SavedServer = {
        id: nextServerId++,
        label: f.label,
        address: f.host,
        port: f.port,
        username: f.username,
        hasPassword,
        saveHistory: true,
        ...NEW_SERVER_FLAGS,
      };
      if (hasPassword) done.passwordsSaved += 1;
      servers = [...servers, server];
      done.added.push({ ...server });
    }
    lastMumbleImport = {
      servers: done.added.map((s) => s.id),
      identity: done.identity?.id ?? null,
    };
    return done;
  }

  function mumbleUndo(): void {
    const last = lastMumbleImport;
    if (last === null) fail("notFound", "nothing to undo");
    lastMumbleImport = null;
    servers = servers.filter((s) => !last.servers.includes(s.id));
    if (last.identity !== null) identities = identities.filter((i) => i.id !== last.identity);
  }

  /** In-memory ban lists for the Server administration window (issue #254). */
  const banLists = new Map<number, BanEntry[]>();
  /** What the kick and ban dialogs read about a person, per server and session (issue #253). */
  const personTargets = new Map<number, Map<number, PersonTarget>>();

  /**
   * What `personTarget` can answer for a person: the rights come from the root channel as the
   * engine reads them, the address from the `UserStats` answer the server only sends to admins.
   */
  // Mumble 1.6 and newer can ban the certificate alone (issue #963).
  const [major = 0, minor = 0] = serverVersion.split(".").map(Number);
  const splitsBanTargets = major > 1 || (major === 1 && minor >= 6);

  function personTargetFor(serverId: number, session: number): PersonTarget | null {
    const seeded = personTargets.get(serverId)?.get(session);
    if (seeded) return seeded;
    const snap = sessions.get(serverId)?.snapshot;
    const user = snap?.users.find((u) => u.session === session);
    if (!snap || !user) return null;
    const root = snap.channels.find((c) => c.id === 0);
    return {
      session,
      // Only documentation addresses (issue #436).
      address: `198.51.100.${String(session)}`,
      onlineSecs: 7200,
      banListReadable: root?.permissions.ban === true,
      certHash: user.certHash,
      canKick: root?.permissions.kick === true,
      canBan: root?.permissions.ban === true,
      certOnlyBan: splitsBanTargets,
    };
  }

  /**
   * The registered accounts a mock server holds (issue #256): the ones nobody is using right now
   * stand here, and the people connected on this server are added to them as they are in the tree.
   * This map is the *server*, not the window: it keeps what a save changed, while the window itself
   * forgets its list when it closes (FR-10.63).
   */
  const registeredOffline = new Map<number, RegisteredUserEntry[]>();
  /** Accounts the user removed here, by server; an online person stops being registered too. */
  const registeredRemoved = new Map<number, Set<number>>();
  /** Ids handed out by name, so an account keeps the same id across reads. */
  const registeredIds = new Map<string, number>();
  let nextRegisteredId = 40;

  function idOfAccount(name: string): number {
    const known = registeredIds.get(name);
    if (known !== undefined) return known;
    const fresh = nextRegisteredId++;
    registeredIds.set(name, fresh);
    return fresh;
  }

  // A mixed list for the tab and the screenshots: accounts used today, days ago and long ago, one
  // without a last channel and one the server has never seen. Fictional names only (issue #436).
  function seedRegistered(): RegisteredUserEntry[] {
    // One clock, so "3 days ago" and the 90-day filter agree with the people in the tree.
    const days = (before: number) => new Date(Date.now() - before * 86_400_000).toISOString();
    return [
      {
        userId: 4,
        name: "Aastrid",
        lastSeen: days(1),
        lastChannel: "Lobby",
        online: false,
        certHash: null,
      },
      {
        userId: 7,
        name: "Bjørn",
        lastSeen: days(2),
        lastChannel: "Lobby",
        online: false,
        certHash: null,
      },
      {
        userId: 12,
        name: "Freya",
        lastSeen: days(4),
        lastChannel: "Squad A",
        online: false,
        certHash: null,
      },
      {
        userId: 15,
        name: "Sigrid",
        lastSeen: days(14),
        lastChannel: "Squad B",
        online: false,
        certHash: null,
      },
      {
        userId: 18,
        name: "Tove",
        lastSeen: days(1),
        lastChannel: "Lobby",
        online: false,
        certHash: null,
      },
      {
        userId: 21,
        name: "Leif",
        lastSeen: days(3),
        lastChannel: "Lobby",
        online: false,
        certHash: null,
      },
      {
        userId: 24,
        name: "Ingrid",
        lastSeen: days(24),
        lastChannel: "Music Room",
        online: false,
        certHash: null,
      },
      {
        userId: 9,
        name: "Ragnar",
        lastSeen: days(127),
        lastChannel: "AFK",
        online: false,
        certHash: null,
      },
      {
        userId: 26,
        name: "Odalys",
        lastSeen: days(204),
        lastChannel: null,
        online: false,
        certHash: null,
      },
      {
        userId: 31,
        name: "Brennan",
        lastSeen: null,
        lastChannel: null,
        online: false,
        certHash: null,
      },
    ];
  }

  function registeredList(serverId: number): RegisteredUserEntry[] {
    if (!registeredOffline.has(serverId)) registeredOffline.set(serverId, seedRegistered());
    const snapshot = sessions.get(serverId)?.snapshot;
    const removed = registeredRemoved.get(serverId) ?? new Set<number>();
    const out = (registeredOffline.get(serverId) ?? [])
      .filter((entry) => !removed.has(entry.userId))
      .map((entry) => ({ ...entry }));
    // The people who are connected hold their accounts here and now, with the certificate the
    // server knows for them.
    for (const user of snapshot?.users ?? []) {
      if (!user.registered || removed.has(idOfAccount(user.name))) continue;
      out.push({
        userId: idOfAccount(user.name),
        name: user.name,
        lastSeen: new Date().toISOString(),
        lastChannel:
          snapshot?.channels.find((channel) => channel.id === user.channelId)?.name ?? null,
        online: true,
        certHash: user.certHash,
      });
    }
    return out;
  }

  /** A few accounts belong to the demo groups, so the detail panel has something to show. */
  function groupsFor(userId: number): string[] {
    if (userId % 3 === 1) return ["officers", "raiders"];
    if (userId % 3 === 2) return ["raiders"];
    return [];
  }

  // A mixed list for screenshots: active and expired entries, one without a name, one network
  // ban, and only documentation addresses (issue #436).
  function seedBans(): BanEntry[] {
    return [
      {
        key: "203.0.113.1/32|a3f9c21e8b4d6f2a1c5e7b9d0f1a2b3c4d5e6f70",
        name: "Mallory",
        certHash: "a3f9c21e8b4d6f2a1c5e7b9d0f1a2b3c4d5e6f70",
        address: "203.0.113.1",
        mask: 32,
        reason: "spam links",
        start: "2026-11-03T20:21:00.000Z",
        durationSecs: 604_800,
        expired: false,
      },
      {
        key: "198.51.100.9/32|",
        name: null,
        certHash: null,
        address: "198.51.100.9",
        mask: 32,
        reason: "flooding",
        start: "2026-10-01T09:00:00.000Z",
        durationSecs: 0,
        expired: false,
      },
      {
        key: "198.51.100.23/32|7c2b8d0e5a1f3c9b6e4d2a8f0b7c5d3e1a9f6b4c",
        name: "Ben",
        certHash: "7c2b8d0e5a1f3c9b6e4d2a8f0b7c5d3e1a9f6b4c",
        address: "198.51.100.23",
        mask: 32,
        reason: "spam links",
        start: "2026-11-01T10:00:00.000Z",
        durationSecs: 2_592_000,
        expired: false,
      },
      {
        key: "192.0.2.0/24|",
        name: null,
        certHash: null,
        address: "192.0.2.0",
        mask: 24,
        reason: "repeated joins from one network",
        start: "2026-09-14T08:00:00.000Z",
        durationSecs: 0,
        expired: false,
      },
      {
        key: "192.0.2.44/32|5e1d9c3b7a2f6048d5b8e1c4a7f2d9b6e3c0a5f8",
        name: "Priya",
        certHash: "5e1d9c3b7a2f6048d5b8e1c4a7f2d9b6e3c0a5f8",
        address: "192.0.2.44",
        mask: 32,
        reason: "flooding in Music Room",
        start: "2026-10-20T18:00:00.000Z",
        durationSecs: 86_400,
        expired: true,
      },
      {
        key: "203.0.113.77/32|",
        name: "Tim",
        certHash: null,
        address: "203.0.113.77",
        mask: 32,
        reason: "abuse",
        start: "2026-10-05T12:00:00.000Z",
        durationSecs: 604_800,
        expired: true,
      },
    ];
  }

  /** Apps "Which app's sound?" offers in the browser mock. */
  const MOCK_SOUND_APPS: SoundApp[] = [
    { id: "music", name: "Music Player", icon: MOCK_MUSIC_ICON },
    { id: "browser", name: "Web Browser", icon: null },
  ];

  const camera = createMockCamera(
    emit,
    () => settings,
    (next) => {
      settings = next;
    },
  );
  const commands: EngineCommands = {
    // identity
    identityGet: () => Promise.resolve(defaultIdentity()),
    identityList: () => Promise.resolve(orderedIdentities().map((i) => ({ ...i }))),
    identityCreate: (name, label) => {
      if (name.trim() === "") fail("invalidInput", "name is required");
      const id = nextIdentityId;
      return Promise.resolve(
        addIdentity(label ?? name.trim(), name.trim(), mockCertHash(`created-${String(id)}`)),
      );
    },
    identityImport: (path, _password, label) => {
      const file = path.split(/[\\/]/).pop() ?? "Imported";
      const name = file.replace(/\.p12$|\.pfx$/i, "");
      // The hash comes from the file, so importing the same file twice is a duplicate.
      return Promise.resolve(addIdentity(label ?? name, name, mockCertHash(path)));
    },
    identityRename: (id, label) => {
      requireIdentity(id);
      if (label.trim() === "") fail("invalidInput", "label is required");
      let renamed = requireIdentity(id);
      renamed = { ...renamed, label: label.trim() };
      identities = identities.map((i) => (i.id === id ? renamed : i));
      return Promise.resolve(renamed);
    },
    identityExport: (id, _path, password) => {
      requireIdentity(id);
      if (password === "") fail("invalidInput", "a password is required");
      return Promise.resolve(null);
    },
    identityDelete: (id) => {
      removeIdentity(id);
      return Promise.resolve(null);
    },
    identitySetDefault: (id) => {
      requireIdentity(id);
      identities = identities.map((i) => ({ ...i, isDefault: i.id === id }));
      return Promise.resolve(orderedIdentities().map((i) => ({ ...i })));
    },

    phoneTransferStart: (identityIds, includeServers) => {
      identityIds.forEach(requireIdentity);
      if (identityIds.length === 0 && !includeServers) fail("invalidInput", "nothing is selected");
      phoneTransfers += 1;
      return Promise.resolve(mockPhoneTransfer(phoneTransfers));
    },
    phoneTransferCancel: () => Promise.resolve(),

    mumbleImportScan: () => Promise.resolve(mumbleScan()),
    mumbleImportApply: (request) => Promise.resolve(mumbleApply(request)),
    mumbleImportUndo: () => {
      mumbleUndo();
      return Promise.resolve(null);
    },

    // servers
    serversList: () => Promise.resolve(servers.map((s) => ({ ...s }))),
    serverAdd: (input) => {
      const server: SavedServer = {
        id: nextServerId++,
        ...serverFields(input),
        hasPassword: input.password.kind === "set",
        saveHistory: true,
        ...NEW_SERVER_FLAGS,
      };
      if (input.password.kind === "set") savedPasswords.set(server.id, input.password.value);
      servers = [...servers, server];
      return Promise.resolve({ ...server });
    },
    serverUpdate: (id, input) => {
      const existing = requireServer(id);
      const hasPassword =
        input.password.kind === "keep" ? existing.hasPassword : input.password.kind === "set";
      const updated: SavedServer = { ...existing, ...serverFields(input), hasPassword };
      if (input.password.kind === "set") savedPasswords.set(id, input.password.value);
      else if (input.password.kind === "clear") savedPasswords.delete(id);
      servers = servers.map((s) => (s.id === id ? updated : s));
      return Promise.resolve({ ...updated });
    },
    serverRemove: (id) => {
      requireServer(id);
      servers = servers.filter((s) => s.id !== id);
      identities = identities.map((i) => ({
        ...i,
        serverIds: i.serverIds.filter((s) => s !== id),
      }));
      history.delete(id);
      return Promise.resolve(null);
    },
    serversReorder: (ids) => {
      const same =
        ids.length === servers.length &&
        new Set(ids).size === ids.length &&
        ids.every((id) => servers.some((s) => s.id === id));
      if (!same) fail("invalidInput", "ids must list every saved server exactly once");
      servers = ids.map((id) => requireServer(id));
      return Promise.resolve(null);
    },
    parseMumbleLink: (url) => Promise.resolve(parseLink(url)),
    // The mock never contacts a server. It answers with figures of its own, and says that nothing
    // was asked while the privacy switch is off — which is what the real command does (issue #175).
    mumbleLinkStats: (url: string, refresh: boolean): Promise<MumbleLinkStats> => {
      parseLink(url);
      if (!settings.linkPreviews) return Promise.resolve({ kind: "privacyOff" });
      // Like the engine, the mock keeps the answer for the session unless the card asks again.
      const stored = queryAnswers.get(url);
      const answer: MumbleLinkStats =
        refresh || stored === undefined
          ? { kind: "answered", pingMs: 12, users: 8, maxUsers: 24, version: serverVersion }
          : stored;
      queryAnswers.set(url, answer);
      return Promise.resolve(answer);
    },
    // The public server browser (issue #68): fictional servers, nothing is contacted.
    publicServersList: () => Promise.resolve(mockPublicServers()),
    publicServerPing: (host: string, port: number) =>
      Promise.resolve(mockPublicServerPing(host, port)),
    mumbleLinkJoin: (url: string) => {
      const link = parseLink(url);
      const saved = servers.find((s) => s.address === link.address && s.port === link.port);
      const outcome: LinkOutcome = saved
        ? { kind: "connecting", serverId: saved.id }
        : { kind: "unknownServer" };
      emit("deepLinkOpened", { link, outcome });
      return Promise.resolve(outcome);
    },

    // session
    connect: (serverId, channelPath, password) => {
      requireServer(serverId);
      requireIdentity();
      currentServerId = serverId;
      sessions.delete(serverId);
      if (voiceServerId === serverId) setVoiceServer(null);
      setState({ state: "connecting", serverId });
      later(() => {
        proceedConnect(serverId, channelPath, password);
      });
      return Promise.resolve(null);
    },
    disconnect: (serverId) => {
      if (!sessions.has(serverId)) return Promise.resolve(null);
      currentServerId = serverId;
      setState({ state: "disconnected", error: null });
      return Promise.resolve(null);
    },
    reconnectCancel: (serverId) => {
      if (sessions.get(serverId)?.state.state === "reconnecting") {
        currentServerId = serverId;
        setState({ state: "disconnected", error: null });
      }
      return Promise.resolve(null);
    },
    connectionsList: () =>
      Promise.resolve([...sessions].map(([serverId, s]) => ({ serverId, state: s.state }))),
    voiceServerGet: () => Promise.resolve(voiceServerId),
    sessionSnapshot: (serverId) => Promise.resolve(sessions.get(serverId)?.snapshot ?? null),
    connectionStats: (serverId) =>
      Promise.resolve(
        sessions.get(serverId)?.state.state === "connected"
          ? {
              ...connectionStats,
              // Follows the setting like the engine, unless a test set its own figure.
              latency:
                connectionStats.latency === DEFAULT_CONNECTION_STATS.latency
                  ? mockLatencyEstimate(activeAudio?.profile.lowLatency ?? settings.lowLatency)
                  : connectionStats.latency,
            }
          : null,
      ),
    certTrustPending: () =>
      Promise.resolve(
        pendingConnect !== null && certPrompts.has(pendingConnect.serverId)
          ? [
              {
                serverId: pendingConnect.serverId,
                fingerprint: MOCK_FINGERPRINT,
                previousFingerprint: certPrompts.get(pendingConnect.serverId) ?? null,
              },
            ]
          : [],
      ),
    certTrustDecide: (serverId, _fingerprint, trust) => {
      const pending = pendingConnect;
      if (pending?.serverId !== serverId) fail("invalidInput", "no trust decision pending");
      pendingConnect = null;
      currentServerId = serverId;
      if (trust) {
        certPrompts.delete(serverId);
        finishConnect(serverId, pending.channelPath);
      } else {
        setState({
          state: "disconnected",
          error: { code: "certificateRejected", message: "certificate not trusted" },
        });
      }
      return Promise.resolve(null);
    },
    setSelfMute: (muted) => {
      currentServerId = voiceServerId ?? focusedServerId;
      const self = selfUser();
      changeSelfVoice(
        muted || !self.selfDeaf ? { selfMute: muted } : { selfMute: false, selfDeaf: false },
      );
      return Promise.resolve(null);
    },
    setSelfDeaf: (deafened) => {
      currentServerId = voiceServerId ?? focusedServerId;
      const self = selfUser();
      if (deafened) {
        if (!self.selfDeaf) muteBeforeDeaf = self.selfMute;
        changeSelfVoice({ selfDeaf: true, selfMute: true });
      } else {
        changeSelfVoice({ selfDeaf: false, selfMute: muteBeforeDeaf });
      }
      return Promise.resolve(null);
    },

    // channels
    voiceLeave: () => {
      const previous = voiceServerId;
      if (previous === null) return Promise.resolve(null);
      // Like the engine: the server stays connected, read-only (muted + deafened).
      if (sessions.get(previous)?.snapshot) {
        currentServerId = previous;
        setSnapshot({ ...requireSnapshot(), readOnly: true, rejoinChannelId: null });
        updateUser(SELF_SESSION, { selfMute: true, selfDeaf: true });
      }
      setVoiceServer(null);
      return Promise.resolve(null);
    },

    channelJoin: (serverId, channelId) => {
      requireSession(serverId);
      // Like a real server, a refused join is answered asynchronously, here with the
      // channel-password prompt (FR-2.78).
      if (!requireChannel(channelId).permissions.enter) {
        emitServer("channelPasswordPrompt", { channelId, step: "required" });
        return Promise.resolve(null);
      }
      // An explicit join turns voice on with the last own mute/deafen choice.
      takeVoice();
      updateUser(SELF_SESSION, { channelId, ...joinedVoice() });
      return Promise.resolve(null);
    },

    channelJoinWithPassword: (serverId, channelId, password) => {
      requireSession(serverId);
      const channel = requireChannel(channelId);
      if (password === "") fail("invalidInput", "password must not be empty");
      if (password !== MOCK_CHANNEL_PASSWORD) {
        emitServer("channelPasswordPrompt", { channelId, step: "wrong" });
        return Promise.resolve(null);
      }
      const tokens = channelTokens.get(serverId) ?? [];
      const saved = { channelId, path: mockChannelPath(requireSnapshot().channels, channelId) };
      const known = tokens.find((t) => t.token === password);
      const lastUsedAt = new Date().toISOString();
      const token = known ?? { token: password, label: null, channels: [], lastUsedAt };
      token.channels = [...token.channels.filter((c) => c.channelId !== channelId), saved];
      token.lastUsedAt = lastUsedAt;
      if (!known) channelTokens.set(serverId, [...tokens, token]);
      const unlocked = { ...channel, permissions: { ...channel.permissions, enter: true } };
      const snap = requireSnapshot();
      snap.channels = snap.channels.map((c) => (c.id === channelId ? unlocked : c));
      emitServer("channelUpserted", { channel: unlocked });
      takeVoice();
      updateUser(SELF_SESSION, { channelId, ...joinedVoice() });
      emitServer("channelPasswordPrompt", { channelId, step: "ended" });
      return Promise.resolve(null);
    },

    channelPasswords: (serverId) => {
      const channels = sessions.get(serverId)?.snapshot?.channels;
      return Promise.resolve(
        (channelTokens.get(serverId) ?? []).map((t) => ({
          label: t.label,
          lastUsedAt: t.lastUsedAt,
          channels: t.channels.map((c) => ({
            ...c,
            found:
              channels === undefined
                ? null
                : mockChannelPath(channels, c.channelId).join("/") === c.path.join("/"),
          })),
        })),
      );
    },

    channelPasswordRename: (serverId, index, label) => {
      const token = channelTokens.get(serverId)?.[index];
      if (token === undefined) fail("invalidInput", "no channel password at this index");
      token.label = label.trim() === "" ? null : label.trim();
      return Promise.resolve(null);
    },

    channelPasswordsRemove: (serverId, indices) => {
      const tokens = channelTokens.get(serverId) ?? [];
      channelTokens.set(
        serverId,
        tokens.filter((_, index) => !indices.includes(index)),
      );
      return Promise.resolve(null);
    },

    accessTokenKnown: (serverId, token) =>
      Promise.resolve(
        (channelTokens.get(serverId) ?? []).some((saved) => saved.token === token.trim()),
      ),

    accessTokenAdd: (serverId, token, label) => {
      const trimmed = token.trim();
      if (trimmed === "") fail("invalidInput", "access token must not be empty");
      const tokens = channelTokens.get(serverId) ?? [];
      if (!tokens.some((saved) => saved.token === trimmed)) {
        const name = label?.trim() ?? "";
        channelTokens.set(serverId, [
          ...tokens,
          { token: trimmed, label: name === "" ? null : name, channels: [], lastUsedAt: null },
        ]);
      }
      return Promise.resolve(null);
    },

    channelDescriptionRequest: (serverId, channelId) => {
      requireSession(serverId);
      const channel = requireChannel(channelId);
      const text = MOCK_FETCHED_DESCRIPTIONS.get(channelId);
      if (channel.description === null && channel.hasDescription && text !== undefined) {
        const updated = { ...channel, description: text };
        const snap = requireSnapshot();
        snap.channels = snap.channels.map((c) => (c.id === channelId ? updated : c));
        emitServer("channelUpserted", { channel: updated });
      }
      return Promise.resolve(null);
    },

    // people
    channelCreate: (serverId, input) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      const parent = requireChannel(input.parentId);
      const allowed = input.temporary
        ? parent.permissions.makeTempChannel
        : parent.permissions.makeChannel;
      if (!allowed) {
        return Promise.resolve(
          refusedChannel("permission", input.temporary ? "makeTempChannel" : "makeChannel"),
        );
      }
      const name = input.name.trim();
      if (snap.channels.some((c) => c.parentId === parent.id && c.name === name)) {
        return Promise.resolve(refusedChannel("channelName", null));
      }
      const id = Math.max(...snap.channels.map((c) => c.id)) + 1;
      const channel: ChannelInfo = {
        id,
        parentId: parent.id,
        name,
        position: input.position,
        permissions: parent.permissions,
        description: input.description,
        hasDescription: input.description !== null,
        maxUsers: input.maxUsers === 0 ? null : input.maxUsers,
        temporary: input.temporary,
        links: [],
        enterRestricted: false,
      };
      snap.channels = [...snap.channels, channel];
      emitServer("channelUpserted", { channel });
      // The server moves the creator into a new temporary channel.
      if (input.temporary) updateUser(SELF_SESSION, { channelId: id });
      return Promise.resolve({ kind: "confirmed", channelId: id });
    },
    channelEdit: (serverId, channelId, change) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      const channel = requireChannel(channelId);
      const linking = change.linksAdd.length > 0 || change.linksRemove.length > 0;
      if (linking && !channel.permissions.linkChannel) {
        return Promise.resolve(refusedChannel("permission", "linkChannel"));
      }
      const editing =
        change.name !== null ||
        change.description !== null ||
        change.parentId !== null ||
        change.position !== null ||
        change.maxUsers !== null;
      if (editing && !channel.permissions.write) {
        return Promise.resolve(refusedChannel("permission", "write"));
      }
      const links = new Set(channel.links);
      change.linksAdd.forEach((id) => links.add(id));
      change.linksRemove.forEach((id) => links.delete(id));
      const updated: ChannelInfo = {
        ...channel,
        name: change.name ?? channel.name,
        parentId: change.parentId ?? channel.parentId,
        position: change.position ?? channel.position,
        maxUsers: change.maxUsers === null ? channel.maxUsers : change.maxUsers || null,
        description: change.description === null ? channel.description : change.description || null,
        hasDescription:
          change.description === null ? channel.hasDescription : change.description !== "",
        links: [...links].sort((a, b) => a - b),
      };
      // Links go both ways, so the other channels change too.
      const others = snap.channels
        .filter((c) => change.linksAdd.includes(c.id) || change.linksRemove.includes(c.id))
        .map((c) => ({
          ...c,
          links: change.linksAdd.includes(c.id)
            ? [...new Set([...c.links, channelId])].sort((a, b) => a - b)
            : c.links.filter((id) => id !== channelId),
        }));
      const changed = new Map([updated, ...others].map((c) => [c.id, c]));
      snap.channels = snap.channels.map((c) => changed.get(c.id) ?? c);
      changed.forEach((c) => {
        emitServer("channelUpserted", { channel: c });
      });
      return Promise.resolve({ kind: "confirmed", channelId });
    },
    channelAclRead: (serverId, channelId) => {
      requireSession(serverId);
      const channel = requireChannel(channelId);
      if (!channel.permissions.write) return fail("permissionDenied", "write");
      return Promise.resolve(structuredClone(aclOf(channelId)));
    },
    channelAclSave: (serverId, acl, startedFrom, force) => {
      requireSession(serverId);
      const current = aclOf(acl.channelId);
      if (!force && JSON.stringify(ownRules(current)) !== JSON.stringify(ownRules(startedFrom))) {
        return Promise.resolve({ kind: "conflict", acl: structuredClone(current) });
      }
      const saved = withPasswordView({ ...structuredClone(acl) });
      channelAcls.set(acl.channelId, saved);
      return Promise.resolve({ kind: "saved", acl: structuredClone(saved) });
    },
    channelPasswordSave: (serverId, channelId, password, startedFrom, force) => {
      requireSession(serverId);
      const current = aclOf(channelId);
      if (!force && JSON.stringify(ownRules(current)) !== JSON.stringify(ownRules(startedFrom))) {
        return Promise.resolve({ kind: "conflict", acl: structuredClone(current) });
      }
      if (current.password.kind === "custom") {
        return fail("invalidInput", "the Join rules are custom; edit them under Permissions");
      }
      const keep = current.rules.filter((r) => r.inherited || !(isDenyAll(r) || isTokenAllow(r)));
      const value = password?.trim() ?? "";
      const rule = (group: string, grant: number, deny: number): AclRuleView => ({
        inherited: false,
        applyHere: true,
        applySubs: false,
        userId: null,
        group,
        grant,
        deny,
      });
      const rules =
        value === "" ? keep : [...keep, rule("all", 0, ENTER_BIT), rule(`#${value}`, ENTER_BIT, 0)];
      const saved = withPasswordView({ ...current, rules });
      channelAcls.set(channelId, saved);
      const snap = requireSnapshot();
      const locked = { ...requireChannel(channelId), enterRestricted: value !== "" };
      snap.channels = snap.channels.map((c) => (c.id === channelId ? locked : c));
      emitServer("channelUpserted", { channel: locked });
      return Promise.resolve({ kind: "saved", acl: structuredClone(saved) });
    },
    channelAclEvaluate: (serverId, acl, rows) => {
      requireSession(serverId);
      // A small stand-in for the core's evaluation: rules for "all" and the row's own group, the
      // last one winning; enough for the editor's tests and screenshots.
      const grid = [0x4, 0x2, 0x8, 0x100, 0x200, 0x800, 0x10, 0x20, 0x1, 0x40, 0x400, 0x80];
      const defaults = 0x2 | 0x4 | 0x8 | 0x100 | 0x200 | 0x800;
      return Promise.resolve(
        rows.map((row) =>
          grid.map((permission) => {
            let verdict: AclVerdict = (defaults & permission) !== 0 ? "allowed" : "denied";
            let rule: number | null = null;
            let overrides: number | null = null;
            for (const [index, r] of acl.rules.entries()) {
              const who = r.group ?? "";
              const hit = who === "all" || (row.kind === "group" && row.name === who);
              if (!hit || ((r.grant | r.deny) & permission) === 0) continue;
              overrides = rule;
              rule = index;
              verdict = (r.deny & permission) !== 0 ? "denied" : "allowed";
            }
            return {
              permission,
              verdict,
              rule,
              overrides,
              reason: rule === null ? null : { kind: "everyone" as const },
              condition: null,
              viaWrite: false,
              superuser: false,
            };
          }),
        ),
      );
    },
    channelAclLockout: (serverId) => {
      requireSession(serverId);
      return Promise.resolve([]);
    },
    channelRemove: (serverId, channelId) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      const channel = requireChannel(channelId);
      if (!channel.permissions.write) {
        return Promise.resolve(refusedChannel("permission", "write"));
      }
      const gone = new Set([channelId]);
      for (let grew = true; grew;) {
        grew = false;
        for (const c of snap.channels) {
          if (c.parentId !== null && gone.has(c.parentId) && !gone.has(c.id)) {
            gone.add(c.id);
            grew = true;
          }
        }
      }
      // The server moves the people in deleted channels to the parent.
      snap.users
        .filter((u) => gone.has(u.channelId))
        .forEach((u) => {
          updateUser(u.session, { channelId: channel.parentId ?? 0 });
        });
      snap.channels = snap.channels.filter((c) => !gone.has(c.id));
      gone.forEach((id) => {
        emitServer("channelRemoved", { channelId: id });
      });
      return Promise.resolve({ kind: "confirmed", channelId });
    },

    personSetVolume: (serverId, session, volume) => {
      requireSession(serverId);
      if (!Number.isInteger(volume) || volume < 0 || volume > 200) {
        fail("invalidInput", "volume must be between 0 and 200");
      }
      updateUser(session, { volume });
      return Promise.resolve(null);
    },
    personSetShareVolume: (serverId, session, volume) => {
      requireSession(serverId);
      if (!Number.isInteger(volume) || volume < 0 || volume > 200) {
        fail("invalidInput", "volume must be between 0 and 200");
      }
      updateUser(session, { shareVolume: volume });
      return Promise.resolve(null);
    },
    personModerate: (serverId, session, action) => {
      requireSession(serverId);
      requireUser(session);
      // As the engine sends it: deafen mutes too, unmuting lifts a deafen (issue #257).
      switch (action.kind) {
        case "mute":
          updateUser(
            session,
            action.on ? { serverMute: true } : { serverMute: false, serverDeaf: false },
          );
          break;
        case "deafen":
          updateUser(
            session,
            action.on ? { serverMute: true, serverDeaf: true } : { serverDeaf: false },
          );
          break;
        case "prioritySpeaker":
          updateUser(session, { prioritySpeaker: action.on });
          break;
        case "unsuppress":
          updateUser(session, { suppressed: false });
          break;
        case "resetComment":
          updateUser(session, { hasComment: false });
          break;
        case "resetAvatar":
          updateUser(session, { hasAvatar: false, avatarHash: null });
          break;
      }
      return Promise.resolve(null);
    },
    personMove: (serverId, session, channelId) => {
      requireSession(serverId);
      requireUser(session);
      // Like a real server, a refused move answers nothing that confirms it; nobody moves.
      if (!requireChannel(channelId).permissions.moveUsers) return Promise.resolve("unconfirmed");
      updateUser(session, { channelId });
      return Promise.resolve("confirmed");
    },
    personSetLocalMute: (serverId, session, muted) => {
      requireSession(serverId);
      updateUser(session, { localMute: muted });
      return Promise.resolve(null);
    },
    personSetNote: (serverId, session, note) => {
      requireSession(serverId);
      requireUser(session);
      if (Array.from(note).length > 1000) fail("invalidInput", "note is too long");
      notes.set(session, note);
      return Promise.resolve(null);
    },
    friendsList: () => Promise.resolve(friendViews()),
    friendAdd: (_serverId, session) => {
      focused();
      if (session === SELF_SESSION) fail("invalidInput", "you cannot be your own friend");
      const user = requireUser(session);
      if (user.certHash === null) {
        fail("invalidInput", "people without a certificate cannot be friends");
      }
      const known = friends.get(user.certHash);
      friends.set(user.certHash, {
        name: user.name,
        addedAt: known?.addedAt ?? new Date().toISOString(),
        lastSeenAt: known?.lastSeenAt ?? null,
      });
      refreshFriends();
      return Promise.resolve(null);
    },
    pmRequests: (serverId) => Promise.resolve(pmRequestsOf(serverId)),
    pmRequestAccept: (serverId, id) => {
      requireSession(serverId);
      const requests = pmRequestsOf(serverId);
      const request = requests.incoming.find((r) => r.id === id);
      if (!request) fail("notFound", "no such request");
      acceptConversation(request.name, request.certHash);
      setPmRequests(serverId, {
        ...requests,
        incoming: requests.incoming.filter((r) => r.id !== id),
      });
      for (const message of request.messages) {
        store(message);
        emitServer("messageReceived", { message });
      }
      return Promise.resolve(null);
    },
    pmRequestDecline: (serverId, id) => {
      requireSession(serverId);
      const requests = pmRequestsOf(serverId);
      if (!requests.incoming.some((r) => r.id === id)) fail("notFound", "no such request");
      setPmRequests(serverId, {
        ...requests,
        incoming: requests.incoming.filter((r) => r.id !== id),
      });
      return Promise.resolve(null);
    },
    chatRequestSend: (serverId, session, note) => {
      requireSession(serverId);
      const user = requireUser(session);
      if (!user.isMumcord || !user.mumcordFeatures.includes("chat-request")) {
        fail("invalidInput", "this person cannot receive chat requests");
      }
      const requests = pmRequestsOf(serverId);
      if (requests.sent.some((r) => r.session === session && !r.accepted)) {
        fail("invalidInput", "a chat request is already pending");
      }
      if (note !== null && Array.from(note).length > 200) fail("invalidInput", "note is too long");
      acceptConversation(user.name, user.certHash);
      setPmRequests(serverId, {
        ...requests,
        sent: [
          ...requests.sent.filter((r) => r.session !== session),
          { session, name: user.name, certHash: user.certHash, accepted: false },
        ],
      });
      return Promise.resolve(null);
    },
    privateConversations: (serverId) => {
      requireSession(serverId);
      const list: PrivateConversation[] = [];
      for (const messages of serverHistory(serverId).values()) {
        const last = messages.at(-1);
        if (last?.conversation.kind !== "private") continue;
        const { certHash } = last.conversation;
        const peer = [...messages].reverse().find((m) => m.senderCertHash === certHash);
        list.push({ last, peerName: peer?.senderName ?? null });
      }
      list.sort((a, b) => Date.parse(b.last.sentAt) - Date.parse(a.last.sentAt));
      return Promise.resolve(list);
    },
    pmConversationPrefs: () => Promise.resolve(pmPrefs),
    pmConversationSetPinned: (serverId, certHash, pinned) => {
      setPmPrefs(serverId, certHash, { pinned });
      return Promise.resolve(null);
    },
    pmConversationMute: (serverId, certHash, minutes) => {
      setPmPrefs(
        serverId,
        certHash,
        minutes === null
          ? { mutedUntil: null, mutedForever: true }
          : {
              mutedUntil: new Date(Date.now() + minutes * 60_000).toISOString(),
              mutedForever: false,
            },
      );
      return Promise.resolve(null);
    },
    pmConversationUnmute: (serverId, certHash) => {
      setPmPrefs(serverId, certHash, { mutedUntil: null, mutedForever: false });
      return Promise.resolve(null);
    },
    blockedUsers: () => Promise.resolve(blockedUsers),
    blockUser: (serverId, session) => {
      requireSession(serverId);
      const user = requireUser(session);
      addBlock(serverId, user.name, user.certHash);
      return Promise.resolve(null);
    },
    blockCert: (serverId, certHash, name) => {
      if (certHash === "") return fail("invalidInput", "a certificate hash is needed");
      addBlock(serverId, name, certHash);
      return Promise.resolve(null);
    },
    unblock: (id) => {
      blockedUsers = blockedUsers.filter((b) => b.id !== id);
      emit("blockedUsersChanged", { users: blockedUsers });
      return Promise.resolve(null);
    },
    acceptedConversations: () => Promise.resolve(acceptedConversations),
    acceptedConversationRevoke: (ownCertHash, certHash) => {
      acceptedConversations = acceptedConversations.filter(
        (c) => c.ownCertHash !== ownCertHash || c.certHash !== certHash,
      );
      emit("acceptedConversationsChanged", { conversations: acceptedConversations });
      return Promise.resolve(null);
    },
    friendRemove: (certHash) => {
      friends.delete(certHash);
      refreshFriends();
      return Promise.resolve(null);
    },
    personProfile: (serverId, session) => {
      requireSession(serverId);
      const user = requireUser(session);
      return Promise.resolve({
        comment: user.hasComment ? `<p>Hi, I am ${user.name}.</p>` : null,
        avatar: user.hasAvatar
          ? ((stress && session !== SELF_SESSION
              ? demoAvatar(`hsl(${String((session * 47) % 360)} 70% 55%)`, "#1e293b")
              : undefined) ??
            (demo ? DEMO_AVATARS.get(session) : undefined) ??
            "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAAd0lEQVR42u3UwQ2AMAwDwE7HGt2DCRmDTdw/KIlFHIRQrHzrE5Qwzn2WzmiggQZoALcoARjRAHCTBUDkOQA6H35FAuCYmz8+EB7/DYCCXJ+gov1dQGiYl1wOSIz4MxW2m3ugavcWTdIeb3Kmmv1VOAxzlgIyUw4sffQx8QiPKKAAAAAASUVORK5CYII=")
          : null,
        note: notes.get(session) ?? "",
      });
    },

    // chat
    sendChannelMessage: (serverId, channelId, html) => {
      requireSession(serverId);
      if (!requireChannel(channelId).permissions.textMessage) {
        fail("permissionDenied", "You may not write in this channel.");
      }
      return Promise.resolve(sendMessage({ kind: "channel", channelId }, html));
    },
    sendPrivateMessage: (serverId, session, html) => {
      requireSession(serverId);
      const user = requireUser(session);
      const conversation: Conversation =
        user.certHash === null
          ? { kind: "privateSession", session }
          : { kind: "private", certHash: user.certHash };
      return Promise.resolve(sendMessage(conversation, html));
    },
    messageReact: (serverId, messageId, emoji, add) =>
      Promise.resolve(messageReact(serverId, messageId, emoji, add)),
    editMessage: (serverId, messageId, html, quoteSnippet) =>
      Promise.resolve(editMessage(serverId, messageId, html, quoteSnippet)),
    deleteMessage: (serverId, messageId, quoteSnippet) =>
      Promise.resolve(deleteMessage(serverId, messageId, quoteSnippet)),
    messageChangeRetry: (serverId, messageId) =>
      Promise.resolve(retryMessageChange(serverId, messageId)),
    messageChangeDiscard: (serverId, messageId) =>
      Promise.resolve(discardMessageChange(serverId, messageId)),
    messageShowReported: (serverId, messageId) =>
      Promise.resolve(showReportedMessage(serverId, messageId)),
    quoteKeys: (_serverId, conversation, quotes) =>
      Promise.resolve(quotes.map((q) => mockQuoteKey(conversation, q.name, q.snippet))),

    // follow
    channelFollow: (serverId, channelId) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      if (!snap.info.followSupported) fail("serverTooOld", "following needs server 1.4 or newer");
      if (!requireChannel(channelId).permissions.listen) {
        fail("permissionDenied", "You may not listen to this channel.");
      }
      if (snap.followedChannelIds.includes(channelId)) return Promise.resolve(null);
      if (!listenedIds(snap).includes(channelId) && listenersOf(snap).length >= maxListeners) {
        fail("listenerLimitReached", "the server's listener limit is reached");
      }
      snap.followedChannelIds = [...snap.followedChannelIds, channelId];
      syncListeners(snap);
      emitServer("followedChannelsChanged", { channelIds: snap.followedChannelIds });
      return Promise.resolve(null);
    },
    channelUnfollow: (serverId, channelId) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      snap.followedChannelIds = snap.followedChannelIds.filter((id) => id !== channelId);
      syncListeners(snap);
      emitServer("followedChannelsChanged", { channelIds: snap.followedChannelIds });
      return Promise.resolve(null);
    },
    // listen (spec 17): the same server-side listener as follow, plus the channel's voices
    channelListen: (serverId, channelId) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      if (!snap.info.followSupported) fail("serverTooOld", "listening needs server 1.4 or newer");
      if (!requireChannel(channelId).permissions.listen) {
        fail("permissionDenied", "You may not listen to this channel.");
      }
      if (listenedIds(snap).includes(channelId)) return Promise.resolve(null);
      if (
        !snap.followedChannelIds.includes(channelId) &&
        listenersOf(snap).length >= maxListeners
      ) {
        fail("listenerLimitReached", "the server's listener limit is reached");
      }
      // The volume of an earlier listen comes back with the channel (FR-17.23).
      const entry = {
        channelId,
        volumePercent: listenVolumes.get(channelId) ?? 100,
        lowerWhileTalking: listenLowering.get(channelId) ?? true,
      };
      snap.listenedChannels = [...snap.listenedChannels, entry].sort(
        (a, b) => a.channelId - b.channelId,
      );
      syncListeners(snap);
      emitServer("listenedChannelsChanged", { channels: snap.listenedChannels });
      return Promise.resolve(null);
    },
    channelUnlisten: (serverId, channelId) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      snap.listenedChannels = snap.listenedChannels.filter((c) => c.channelId !== channelId);
      syncListeners(snap);
      emitServer("listenedChannelsChanged", { channels: snap.listenedChannels });
      return Promise.resolve(null);
    },
    channelSetListenVolume: (serverId, channelId, percent, save) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      requireChannel(channelId);
      if (percent > 150) fail("invalidInput", "listening volume must be 0–150");
      if (save) listenVolumes.set(channelId, percent);
      if (listenedIds(snap).includes(channelId)) {
        snap.listenedChannels = snap.listenedChannels.map((c) =>
          c.channelId === channelId ? { ...c, volumePercent: percent } : c,
        );
        emitServer("listenedChannelsChanged", { channels: snap.listenedChannels });
      }
      return Promise.resolve(null);
    },
    channelSetListenLowering: (serverId, channelId, lower) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      requireChannel(channelId);
      listenLowering.set(channelId, lower);
      if (listenedIds(snap).includes(channelId)) {
        snap.listenedChannels = snap.listenedChannels.map((c) =>
          c.channelId === channelId ? { ...c, lowerWhileTalking: lower } : c,
        );
        emitServer("listenedChannelsChanged", { channels: snap.listenedChannels });
      }
      return Promise.resolve(null);
    },
    // The mock plays no sound, so there is nothing to lower.
    listenSetLoweredLevel: () => Promise.resolve(null),
    channelFollowAll: (serverId) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      if (!snap.info.followSupported) fail("serverTooOld", "following needs server 1.4 or newer");
      const own = snap.users.find((u) => u.session === SELF_SESSION)?.channelId;
      const summary = { followed: 0, limitReached: 0, notAllowed: 0, noAnswer: 0 };
      const followed = [...snap.followedChannelIds];
      for (const channel of snap.channels) {
        if (channel.id === own || followed.includes(channel.id)) continue;
        if (!channel.permissions.listen) summary.notAllowed += 1;
        else if (followed.length >= maxListeners) summary.limitReached += 1;
        else {
          followed.push(channel.id);
          summary.followed += 1;
        }
      }
      if (summary.followed > 0) {
        snap.followedChannelIds = followed;
        syncListeners(snap);
        emitServer("followedChannelsChanged", { channelIds: followed });
      }
      return Promise.resolve(summary);
    },
    channelUnfollowAll: (serverId) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      snap.followedChannelIds = [];
      syncListeners(snap);
      emitServer("followedChannelsChanged", { channelIds: [] });
      return Promise.resolve(null);
    },
    conversationShown: (serverId, conversation, shown) => {
      const open = shownConversations.get(serverId);
      if (shown) shownConversations.set(serverId, conversation);
      else if (open && conversationKey(open) === conversationKey(conversation)) {
        shownConversations.delete(serverId);
      }
      return Promise.resolve();
    },
    conversationMarkRead: (serverId, conversation) => {
      requireSession(serverId);
      setUnread(conversation, 0);
      return Promise.resolve(null);
    },

    // history
    historyLoad: (serverId, conversation, before, limit) => {
      requireSession(serverId);
      const all = serverHistory(serverId).get(conversationKey(conversation)) ?? [];
      const end = before === null ? all.length : all.findIndex((m) => m.id === before);
      const stop = end === -1 ? all.length : end;
      return Promise.resolve(all.slice(Math.max(0, stop - limit), stop));
    },
    historyClear: (scope: HistoryScope) => {
      const now = new Date().toISOString();
      if (scope.kind === "all") {
        history.clear();
        clearedAt.set(clearedKey(null, null), now);
      } else if (scope.kind === "server") {
        history.delete(scope.serverId);
        clearedAt.set(clearedKey(scope.serverId, null), now);
      } else {
        serverHistory(scope.serverId).delete(conversationKey(scope.conversation));
        if (scope.conversation.kind === "channel") {
          clearedAt.set(clearedKey(scope.serverId, scope.conversation.channelId), now);
        }
      }
      return Promise.resolve(null);
    },
    historyClearedAt: (serverId, channelId) => {
      requireSession(serverId);
      const marks = [
        clearedAt.get(clearedKey(serverId, channelId)),
        clearedAt.get(clearedKey(serverId, null)),
        clearedAt.get(clearedKey(null, null)),
      ].filter((at) => at !== undefined);
      return Promise.resolve(marks.sort().at(-1) ?? null);
    },
    historySetSaving: (serverId, enabled) => {
      requireServer(serverId);
      servers = servers.map((s) => (s.id === serverId ? { ...s, saveHistory: enabled } : s));
      return Promise.resolve(null);
    },

    // profile
    setOwnAvatar: (serverId, path) => {
      requireSession(serverId);
      updateUser(SELF_SESSION, {
        hasAvatar: path !== null,
        avatarHash: path === null ? null : `own-${path}`,
      });
      return Promise.resolve(null);
    },
    setOwnComment: (serverId, html) => {
      requireSession(serverId);
      checkSize(html);
      updateUser(SELF_SESSION, { hasComment: html !== "" });
      return Promise.resolve(null);
    },
    defaultAvatarGet: () => Promise.resolve(defaultAvatar),
    defaultAvatarSet: (path) => {
      defaultAvatar = path === null ? null : MOCK_DEFAULT_AVATAR;
      return Promise.resolve(defaultAvatar);
    },
    registerSelf: (serverId) => {
      requireSession(serverId);
      const root = requireSnapshot().channels.find((c) => c.parentId === null);
      if (!root?.permissions.registerSelf) fail("permissionDenied", "Registration is not allowed.");
      updateUser(SELF_SESSION, { registered: true });
      return Promise.resolve(null);
    },

    // links
    openLink: (url) => {
      // Browser preview without Tauri: a new tab without access to this page.
      window.open(url, "_blank", "noopener,noreferrer");
      return Promise.resolve(null);
    },
    linkPreview: (url) =>
      Promise.resolve(settings.linkPreviews ? mockLinkPreview(url, demo) : null),
    inlineImage: (url) =>
      Promise.resolve(settings.linkPreviews ? mockInlineImage(url, demo) : null),
    audioInfo: (url) => Promise.resolve(settings.linkPreviews ? mockAudioInfo(url) : null),
    audioFile: (url) =>
      Promise.resolve(
        settings.linkPreviews && mockAudioInfo(url) !== null ? mockAudioFile() : null,
      ),
    audioSave: () => Promise.resolve(true),
    previewDismiss: (messageId, url) => {
      for (const conversations of history.values()) {
        for (const messages of conversations.values()) {
          const message = messages.find((m) => m.id === messageId);
          if (message && !message.dismissedPreviews.includes(url))
            message.dismissedPreviews.push(url);
        }
      }
      return Promise.resolve(null);
    },
    emojiUsage: () => Promise.resolve([...emojiUsage]),
    emojiUse: (emoji, reaction) => {
      const old = emojiUsage.find((u) => u.emoji === emoji);
      const next: EmojiUsage = {
        emoji,
        textUses: (old?.textUses ?? 0) + (reaction ? 0 : 1),
        reactionUses: (old?.reactionUses ?? 0) + (reaction ? 1 : 0),
        lastUsedAt: Date.now(),
      };
      emojiUsage = [next, ...emojiUsage.filter((u) => u.emoji !== emoji)].slice(0, 200);
      return Promise.resolve(null);
    },
    gifFavorites: () => Promise.resolve([...gifFavorites]),
    gifFavoriteAdd: (url) => {
      if (!/^https?:\/\//i.test(url)) fail("invalidInput", "favorites need an http(s) link");
      gifFavorites = [url, ...gifFavorites.filter((u) => u !== url)].slice(0, 200);
      return Promise.resolve(null);
    },
    gifFavoriteRemove: (url) => {
      gifFavorites = gifFavorites.filter((u) => u !== url);
      return Promise.resolve(null);
    },
    gifFavoriteUse: (url) => {
      if (gifFavorites.includes(url))
        gifFavorites = [url, ...gifFavorites.filter((u) => u !== url)];
      return Promise.resolve(null);
    },
    saveImage: () => Promise.resolve(true),
    copyImage: () => Promise.resolve(null),
    saveText: () => Promise.resolve(true),
    // The browser's own clipboard stands in for the system one.
    copyText: (text) => navigator.clipboard.writeText(text).then(() => null),
    // The browser has no native file drops; dropped files arrive as `File` objects instead.
    readDroppedImage: () =>
      Promise.reject(new EngineError("notFound", "no native file drops in the mock")),
    // Browsers hand pasted files to the page themselves; there is no native clipboard to read.
    clipboardFiles: () => Promise.resolve([]),
    clipboardImage: () => Promise.resolve(null),
    // Full images (FR-1.60c): kept originals are "fetched" back at once, with one progress event.
    fullImageKeep: (dataUrl) => {
      if (!settings.offerFullImages)
        fail("invalidInput", "offering full-size images is switched off");
      let hash = 0x811c9dc5;
      for (let i = 0; i < dataUrl.length; i++)
        hash = Math.imul(hash ^ dataUrl.charCodeAt(i), 16777619);
      const hex = (hash >>> 0).toString(16).padStart(8, "0").repeat(8);
      const reference = `${hex}:${String(Math.max(1, Math.floor(dataUrl.length * 0.75)))}`;
      fullImages.set(reference, dataUrl);
      return Promise.resolve(reference);
    },
    historySearchLocal: (serverId, conversation, query, before) => {
      requireSession(serverId);
      const terms = searchTerms(query);
      if (terms.length === 0) fail("invalidInput", "type at least 3 characters");
      const all = serverHistory(serverId).get(conversationKey(conversation)) ?? [];
      const hits = all
        .filter((m) => matchesAll(plainOf(m.body), terms))
        .filter((m) => before === null || Date.parse(m.sentAt) < (before.sentAt ?? Infinity))
        .reverse()
        .map((m) => ({
          messageId: m.id,
          senderName: m.senderName,
          senderCertHash: m.senderCertHash,
          sentAt: m.sentAt,
          excerpt: plainOf(m.body).slice(0, 300),
          refKey: refOf(m),
        }));
      return Promise.resolve({ hits, next: null, indexComplete: true });
    },
    historySearchHolders: (serverId, channelId) => {
      requireSession(serverId);
      const bot = searchBots.get(channelId);
      return Promise.resolve(bot ? [{ session: BOT_SESSION, name: bot.botName }] : []);
    },
    historySearchRemote: (serverId, channelId, query) => {
      requireSession(serverId);
      const bot = searchBots.get(channelId);
      if (!bot) return Promise.resolve([]);
      const terms = searchTerms(query);
      const holder = { session: BOT_SESSION, name: bot.botName };
      const hits = bot.lines
        .filter((line) => matchesAll(plainOf(line.body), terms))
        .map((line) => ({
          refKey: refOf(line),
          sentAt: line.sentAt,
          sentAtMs: Date.parse(line.sentAt),
          senderName: line.senderName,
          senderCertHash: null,
          excerpt: plainOf(line.body).slice(0, 300),
        }))
        .sort((a, b) => b.sentAtMs - a.sentAtMs);
      return new Promise((resolve) => {
        setTimeout(() => {
          resolve([
            bot.silent
              ? { holder, slow: bot.slow, outcome: { kind: "timeout" } }
              : { holder, slow: bot.slow, outcome: { kind: "hits", hits, more: false } },
          ]);
        }, bot.delayMs);
      });
    },
    historySearchContext: (serverId, channelId, _holder, refKey, sentAtMs) => {
      requireSession(serverId);
      const bot = searchBots.get(channelId);
      if (!bot) fail("notFound", "no such history bot");
      const sorted = [...bot.lines].sort((a, b) => Date.parse(a.sentAt) - Date.parse(b.sentAt));
      const at = sorted.findIndex(
        (line) => refOf(line) === refKey && Date.parse(line.sentAt) === sentAtMs,
      );
      return Promise.resolve(
        sorted.slice(Math.max(0, at - 20), at + 21).map((line) => ({
          senderName: line.senderName,
          senderCertHash: null,
          sentAt: line.sentAt,
          body: line.body,
          hit: refOf(line) === refKey,
        })),
      );
    },
    historySyncRequest: (serverId, channelId) => {
      requireSession(serverId);
      const snap = requireSnapshot();
      if (!snap.info.followSupported)
        fail("serverTooOld", "history sync needs a Mumble 1.4+ server");
      if (channelId !== selfUser().channelId && !snap.followedChannelIds.includes(channelId))
        fail("notFound", "channel is neither joined nor followed");
      const offer = offeredHistory.get(channelId);
      emitServer("historySyncStatus", {
        channelId,
        running: true,
        added: 0,
        holder: offer?.holderName ?? null,
        fast: false,
        end: null,
        limitDays: null,
        limitHolder: null,
      });
      offeredHistory.delete(channelId);
      const messages: ChatMessage[] = (offer?.lines ?? []).map((line) => ({
        id: String(nextMessageId++),
        conversation: { kind: "channel", channelId },
        senderName: line.senderName,
        senderCertHash: null,
        senderSession: null,
        own: false,
        sentAt: line.sentAt,
        body: line.body,
        dismissedPreviews: [],
        syncedFrom: offer?.holderName ?? null,
        passedOn: line.passedOn === true,
        editedAt: null,
        deletedAt: null,
        quoteKeys: [],
        pending: null,
        reported: null,
        reactions: [],
        file: null,
      }));
      messages.sort((a, b) => Date.parse(a.sentAt) - Date.parse(b.sentAt));
      for (const message of messages) storeByTime(message);
      if (messages.length > 0) emitServer("historySynced", { channelId, messages });
      // One offer is one page: afterwards nobody has anything older, a history bot shares
      // nothing older, or this device keeps nothing older.
      const botLimit = offer?.botLimit === true;
      emitServer("historySyncStatus", {
        channelId,
        running: false,
        added: messages.length,
        holder: null,
        fast: false,
        end: botLimit
          ? "holderLimit"
          : settings.historyMaxAgeDays === null
            ? "exhausted"
            : "ownLimit",
        limitDays: botLimit ? null : settings.historyMaxAgeDays,
        limitHolder: botLimit ? offer.holderName : null,
      });
      return Promise.resolve(null);
    },
    fullImageFetch: (serverId, reference) => {
      requireSession(serverId);
      const src = settings.loadFullImages ? (fullImages.get(reference) ?? null) : null;
      if (src !== null) emitServer("fullImageProgress", { reference, received: 1, total: 1 });
      return Promise.resolve(src);
    },
    previewCacheClear: () => {
      const freed = cachedPreviewBytes;
      cachedPreviewBytes = 0;
      return Promise.resolve(freed);
    },

    cacheSizes: () =>
      Promise.resolve({
        previewsKib: Math.ceil(cachedPreviewBytes / 1024),
        webKib: cachedWebKib,
        tempKib: cachedTempKib,
      }),
    cacheClear: (kinds) => {
      let freedKib = 0;
      if (kinds.includes("previews")) {
        freedKib += Math.ceil(cachedPreviewBytes / 1024);
        cachedPreviewBytes = 0;
      }
      if (kinds.includes("webEngine")) {
        freedKib += cachedWebKib;
        cachedWebKib = 0;
      }
      if (kinds.includes("temp")) {
        freedKib += cachedTempKib;
        cachedTempKib = 0;
      }
      return Promise.resolve({ freedKib, webPending: kinds.includes("webEngine") });
    },

    // now playing: no media player in the mock; other people's tracks come from `mock.emit`.
    nowPlayingStatus: () => Promise.resolve({ supported: true, track: null }),
    nowPlayingCover: () => Promise.resolve(null),

    // now gaming: no game detection in the mock; other people's games come from `mock.emit`.
    nowGamingStatus: () => Promise.resolve({ supported: true, game: null }),
    nowGamingIcon: () => Promise.resolve(null),
    nowGamingJoin: () => Promise.resolve(null),

    // positional audio: no game delivers positions in the mock unless `?mockPositional` asks
    // for one; "3D" icons come from `mock.emit`.
    positionalStatus: () => Promise.resolve(positional.status()),
    positionalViewerOpen: () => Promise.resolve(positional.open()),
    positionalViewerClose: () => Promise.resolve(null),

    gamePluginsList: () => Promise.resolve(gamePlugins.overview()),
    gamePluginSetEnabled: (id, enabled) => {
      const plugin = gamePlugins.find(id);
      if (!plugin) fail("notFound", "no such game plugin");
      if (enabled && plugin.state === "managedElsewhere") {
        fail("invalidInput", "the game plugin is installed as a Mumble plugin");
      }
      if (gamePlugins.setEnabled(id, enabled) === "needsConfirmation") {
        fail("invalidInput", "the game plugin file needs the user's confirmation");
      }
      return Promise.resolve(gamePlugins.overview());
    },
    gamePluginConsent: (id) => {
      const consent = gamePlugins.consent(id);
      if (!consent) fail("notFound", "no such game plugin");
      return Promise.resolve(consent);
    },
    gamePluginConsentCancel: (token) => {
      gamePlugins.cancel(token);
      return Promise.resolve(null);
    },
    gamePluginApprove: (token) => {
      if (gamePlugins.approve(token) === null) {
        fail("notFound", "this plugin file is no longer waiting for a decision");
      }
      return Promise.resolve(gamePlugins.overview());
    },
    gamePluginsNoticeDismiss: () => {
      gamePlugins.dismissNotice();
      return Promise.resolve(null);
    },

    // third-party Mumble plugins (spec 19); the list and its variants live in mockMumblePlugins
    mumblePluginsList: () => Promise.resolve(mumblePlugins.list()),
    mumblePluginsPick: () => Promise.resolve(mumblePlugins.pick()),
    mumblePluginsInspect: (path) => Promise.resolve(mumblePlugins.inspect(path)),
    mumblePluginsApproveChanged: (id) => Promise.resolve(mumblePlugins.approveChanged(id)),
    mumblePluginsInstall: (token, keepSettings) =>
      Promise.resolve(mumblePlugins.install(token, keepSettings)),
    mumblePluginsSetPermission: (id, permission, on) => {
      mumblePlugins.setPermission(id, permission, on);
      return Promise.resolve(null);
    },
    mumblePluginsSetSandbox: (id, on) => {
      mumblePlugins.setSandbox(id, on);
      return Promise.resolve(null);
    },
    mumblePluginsKeyEvent: () => Promise.resolve(null),
    mumblePluginsCancel: (token) => {
      mumblePlugins.cancel(token);
      return Promise.resolve(null);
    },
    mumblePluginsRemove: (id) => {
      mumblePlugins.remove(id);
      return Promise.resolve(null);
    },
    mumblePluginsSetEnabled: (id, enabled) => {
      mumblePlugins.setEnabled(id, enabled);
      return Promise.resolve(null);
    },
    mumblePluginsSelectServer: () => Promise.resolve(),

    // in-game overlay (FR-1.46b)
    ingameOverlayState: () => Promise.resolve(ingameOverlay),
    ingameOverlaySetMode: (mode) => {
      const games = ingameOverlay.games.map((g) => ({ ...g, effective: effectOf({ ...g }) }));
      return setIngameOverlay({ ...ingameOverlay, mode, games });
    },
    ingameOverlaySetGame: (entry) => {
      const withEffect = { ...entry, effective: effectOf(entry) };
      const games = ingameOverlay.games.filter((g) => !sameKey(g.key, entry.key));
      games.push(withEffect);
      const known = ingameOverlay.known.filter((k) => !sameKey(k.key, entry.key));
      return setIngameOverlay({ ...ingameOverlay, games, known });
    },
    ingameOverlayRemoveGame: (key) =>
      setIngameOverlay({
        ...ingameOverlay,
        games: ingameOverlay.games.filter((g) => !sameKey(g.key, key)),
      }),

    // settings
    settingsGet: () => Promise.resolve({ ...settings }),
    settingsDefault: () => Promise.resolve({ ...DEFAULT_SETTINGS }),
    telemetryPreview: () => Promise.resolve(mockTelemetryPreview(settings)),
    settingsUpdate: (next) => {
      const positionalSwitched = next.positional.enabled !== settings.positional.enabled;
      const mumblePluginsSwitched = next.mumblePluginsAllowed !== settings.mumblePluginsAllowed;
      const remoteSwitched = next.remoteControl !== settings.remoteControl;
      // The own sounds are read-only here, as in the engine: the custom_sound commands change them.
      settings = { ...next, customSounds: settings.customSounds };
      emit("readAloudChanged", { status: readAloudStatus() });
      if (remoteSwitched) emit("remoteControlState", remoteControlState());
      if (mumblePluginsSwitched) mumblePlugins.allowedChanged();
      if (positionalSwitched) {
        emit("positionalStatusChanged", { status: positional.status() });
        emit("positionalViewerUpdated", { viewer: positional.viewer() });
      }
      return Promise.resolve({ ...settings });
    },

    // audio
    audioDevices: () => Promise.resolve(DEVICES),
    bitrateMax: () => Promise.resolve<number | null>(null),
    systemEchoReferenceStatus: () => Promise.resolve(echoReferenceStatus()),
    systemEchoReferenceRequestPermission: () => Promise.resolve(null),
    systemEchoReferenceOpenPermissionSettings: () => Promise.resolve(null),
    latencyEstimate: () =>
      Promise.resolve(mockLatencyEstimate(activeAudio?.profile.lowLatency ?? settings.lowLatency)),
    channelAudioProfiles: (serverId) => {
      requireSession(serverId);
      return Promise.resolve(channelAudioEntries(serverId));
    },
    channelAudioProfileSet: (serverId, channelId, profile) => {
      requireSession(serverId);
      requireChannel(channelId);
      const kbps = profile?.bitrateKbps;
      if (kbps != null && (kbps < 16 || kbps > 510)) {
        fail("invalidInput", "bitrate must be 16–510 kbit/s");
      }
      const saved = channelAudio.get(serverId) ?? new Map<number, ChannelAudioProfile>();
      if (profile) saved.set(channelId, { ...profile });
      else saved.delete(channelId);
      channelAudio.set(serverId, saved);
      emitServer("channelAudioProfilesChanged", { profiles: channelAudioEntries(serverId) });
      syncActiveAudio();
      return Promise.resolve(null);
    },
    activeAudioProfile: () => Promise.resolve(activeAudio),
    micTestStart: () => {
      clearInterval(micTimer);
      clearTimeout(micPhaseTimer);
      micTimer = setInterval(() => {
        emit("micLevel", { level: Math.random() * 0.6 });
      }, 50);
      emit("micTestPhaseChanged", { phase: "recording" });
      micPhaseTimer = setTimeout(() => {
        emit("micTestPhaseChanged", { phase: "playing" });
        micPhaseTimer = setTimeout(() => {
          clearInterval(micTimer);
          micTimer = undefined;
          emit("micTestPhaseChanged", { phase: "done" });
        }, MIC_TEST_PHASE_MS);
      }, MIC_TEST_PHASE_MS);
      return Promise.resolve(null);
    },
    audioTestSound: () => Promise.resolve(null),
    audioPreviewSoundTheme: () => Promise.resolve(null),
    audioPreviewEventSound: () => Promise.resolve(null),
    ...soundPacks.commands,
    micTestStop: () => {
      clearInterval(micTimer);
      clearTimeout(micPhaseTimer);
      micTimer = undefined;
      return Promise.resolve(null);
    },

    // whisper and shout
    whisperSetup: () => Promise.resolve(whisperSetup()),
    whisperTargetsSave: (targets) => {
      const keys = targets.flatMap((target) => (target.hotkey === null ? [] : [target.hotkey]));
      if (new Set(keys).size !== keys.length || keys.includes(settings.pttKey ?? "")) {
        return Promise.reject(new EngineError("invalidInput", "whisper key already in use"));
      }
      whisperTargets = targets;
      return Promise.resolve(whisperSetup());
    },
    whisperKeyCheck: (targetId, key) => {
      const taken =
        key === settings.pttKey ||
        whisperTargets.some((target) => target.id !== targetId && target.hotkey === key);
      return taken
        ? Promise.reject(new EngineError("invalidInput", "whisper key already in use"))
        : Promise.resolve(key.replace(/^Key|(?<=\+)Key/g, ""));
    },
    whisperStart: (targetId) => {
      const state: WhisperState = whisperTargets.some((target) => target.id === targetId)
        ? { state: "active", targetId, held: false }
        : { state: "denied", targetId, reason: "unknownTarget", channel: null };
      emit("whisperStateChanged", { state });
      return Promise.resolve(state);
    },
    whisperStop: () => {
      emit("whisperStateChanged", { state: { state: "idle" } });
      return Promise.resolve(null);
    },

    remoteControlState: () => Promise.resolve(remoteControlState()),

    // push-to-talk
    pttAvailability: () => Promise.resolve<PttAvailability>({ status: "available" }),
    // Mouse buttons come back unchanged (no desktop dialog), keyboard keys as "F13" (the demo
    // keeps the pressed key so screenshots show a realistic shortcut).
    pttCaptureKey: (key) => Promise.resolve(demo || /^Mouse(Middle|4|5)$/.test(key) ? key : "F13"),
    pttMouseStatus: () => Promise.resolve<PttMouseStatus>({ support: "native", state: "ready" }),
    pttCaptureCancel: () => Promise.resolve(null),

    // global hotkeys (#64)
    hotkeyCheck: (key, slot) => {
      const canonical = mockHotkey(key);
      const same = (other: string | null) => other !== null && mockHotkey(other) === canonical;
      const inApp = MOCK_IN_APP_SHORTCUTS[canonical];
      const index = settings.hotkeys.findIndex(
        (h, i) => !(slot.kind === "hotkey" && slot.index === i) && same(h.key),
      );
      const conflict: HotkeyConflict | null =
        inApp !== undefined
          ? { kind: "inApp", shortcut: inApp }
          : slot.kind !== "pushToTalk" && same(settings.pttKey)
            ? { kind: "pushToTalk" }
            : index >= 0
              ? { kind: "hotkey", index }
              : slot.kind !== "camera" && same(settings.cameraHotkey)
                ? { kind: "camera" }
                : null;
      return Promise.resolve({ key: canonical, conflict });
    },
    hotkeysStatus: () =>
      Promise.resolve<HotkeysStatus>({ mode: "global", failed: [], cameraFailed: false }),
    pttSession: () =>
      Promise.resolve({ waylandDesktop: false, compatibilityActive: false, kde: false }),
    pttOpenKdeX11Settings: () => Promise.resolve(null),
    pttKdeX11Access: () => Promise.resolve({ allowed: false, undoAvailable: false }),
    pttKdeX11AllowMouse: () => Promise.resolve({ allowed: true, undoAvailable: true }),
    pttKdeX11Undo: () => Promise.resolve({ allowed: false, undoAvailable: false }),

    // app
    appRestart: () => Promise.resolve(null),
    // Only the inline script in index.html calls this, to show the native window.
    appStartPainted: () => Promise.resolve(),
    closeChoice: (choice, remember) => {
      if (remember) settings = { ...settings, closeBehaviour: choice };
      return Promise.resolve(null);
    },
    linkHandlerStatus: () => Promise.resolve(linkHandler),
    linkHandlerRegister: () => {
      linkHandler = true;
      return Promise.resolve(null);
    },
    // Mock links arrive only via `api.mock.emit("deepLinkOpened", …)`.
    deepLinkTakePending: () => Promise.resolve(null),
    pluginsTakePendingLink: () => Promise.resolve(null),

    // plugins (spec 06): no plugin is installed in the mock; UI tasks extend this.
    // A plugin activity line (FR-11.9) needs a running plugin, so the mock has none: a mock client
    // drives `activityEvent` with `mock.emit` instead.
    pluginsList: () =>
      Promise.resolve({ noPlugins: false, allOff: false, plugins: [], refused: [] }),
    // Servers older than 1.4 pass no plugin data (FR-6.38).
    pluginsSharedSupported: () =>
      Promise.resolve(!serverVersion.startsWith("1.3") && !serverVersion.startsWith("1.2")),
    pluginRelayAvailability: () => Promise.resolve({ kind: "available", kbps: 64 }),
    pluginRelayUsage: () => Promise.resolve([]),
    pluginsIndex: () => Promise.resolve({ freshness: "fresh", notice: null, plugins: [] }),
    pluginReposList: () => Promise.resolve(repositories.map((r) => ({ ...r }))),
    pluginRepoPreview: (url, expectedKey) => Promise.resolve(previewRepository(url, expectedKey)),
    pluginRepoAdd: (url, expectedKey) => {
      if (repositories.length >= 10) fail("invalidInput", "at most 10 plugin repositories");
      const preview = previewRepository(url, expectedKey);
      if (repositories.some((r) => r.url === preview.url)) {
        fail("invalidInput", "this plugin repository is already in the list");
      }
      const added: RepositoryView = {
        id: nextRepositoryId++,
        url: preview.url,
        name: preview.name,
        fingerprint: preview.fingerprint,
        enabled: true,
        keyChanged: false,
        lastChecked: null,
        installedPlugins: 0,
      };
      repositories = [...repositories, added];
      emit("pluginsChanged", {});
      return Promise.resolve({ ...added });
    },
    pluginRepoSetEnabled: (id, enabled) => {
      repositories = repositories.map((r) => (r.id === id ? { ...r, enabled } : r));
      emit("pluginsChanged", {});
      return Promise.resolve(null);
    },
    pluginRepoRemove: (id) => {
      repositories = repositories.filter((r) => r.id !== id);
      emit("pluginsChanged", {});
      return Promise.resolve(null);
    },
    pluginRepoReviewKey: (id) => {
      const found = repositories.find((r) => r.id === id);
      if (!found) fail("notFound", "no such repository");
      return Promise.resolve({
        name: found.name,
        oldFingerprint: found.fingerprint,
        newFingerprint: "0F0F0F0F0F0F0F0F",
      });
    },
    pluginRepoAcceptKey: (id) => {
      repositories = repositories.map((r) =>
        r.id === id ? { ...r, enabled: true, keyChanged: false } : r,
      );
      emit("pluginsChanged", {});
      return Promise.resolve(null);
    },
    pluginInstall: () => notImplemented("pluginInstall"),
    pluginInstallPrepare: () => fail("notFound", "plugin not in the list"),
    pluginIndexImage: () => fail("notFound", "plugin not in the list"),
    pluginSuggestionNotNow: () => Promise.resolve(null),
    pluginSuggestionInstalled: () => Promise.resolve(null),
    pluginSuggestionsDismissServer: () => Promise.resolve(null),
    pluginSetEnabled: () => fail("notFound", "no such plugin"),
    pluginSetPermissions: () => fail("notFound", "no such plugin"),
    pluginSetVisibility: () => fail("notFound", "no such plugin"),
    pluginSetNotifications: () => fail("notFound", "no such plugin"),
    pluginSetPinned: () => fail("notFound", "no such plugin"),
    pluginRemove: () => fail("notFound", "no such plugin"),
    pluginUpdates: () => Promise.resolve([]),
    pluginUpdateReviewPrepare: () => fail("notFound", "no update for this plugin"),
    pluginCheckNow: () => Promise.resolve(null),
    pluginApplyUpdate: () => fail("notFound", "no update for this plugin"),
    pluginScore: () => fail("notFound", "plugin not in the list"),
    pluginConfirmUpdateHighRisk: () => fail("notFound", "no update for this plugin"),
    pluginSkipUpdateVersion: () => fail("notFound", "no update for this plugin"),
    pluginWebsites: () => fail("notFound", "no such plugin"),
    pluginPlatformSettings: () => Promise.resolve(platformSettings),
    pluginSoundMeter: () => Promise.resolve(0),
    pluginSetPlatformSettings: (settings) => {
      platformSettings = { ...settings };
      return Promise.resolve(null);
    },
    pluginSidePanelWidth: (plugin) => Promise.resolve(sidePanelWidths.get(plugin) ?? null),
    pluginSetSidePanelWidth: (plugin, width) => {
      // null resets to the default width, like the real command.
      if (width === null) sidePanelWidths.delete(plugin);
      else sidePanelWidths.set(plugin, Math.min(32, Math.max(18, width)));
      return Promise.resolve(null);
    },
    pluginExportData: () => fail("notFound", "no such plugin"),
    pluginResetData: () => fail("notFound", "no such plugin"),
    pluginDevLoad: () => notImplemented("pluginDevLoad"),
    pluginDevReload: () => fail("notFound", "no such plugin"),
    pluginDevUnload: () => fail("notFound", "no such plugin"),
    pluginsSetAllOff: () => Promise.resolve(null),
    pluginSetBadge: () => Promise.resolve(null),
    pluginDiagnostics: () => fail("notFound", "no such plugin"),
    pluginsUiTrees: () => Promise.resolve([]),
    pluginAsset: () => fail("notFound", "no such asset"),
    pluginsSetAppearance: () => Promise.resolve(null),
    pluginsSetPageTheme: () => Promise.resolve(null),
    pluginUiAction: () => fail("invalidInput", "no such action on screen"),
    pluginReenableWeb: () => Promise.resolve(null),
    pluginFramesMute: (plugin, muted) => {
      applyFrameMute(plugin, muted);
      emit("pluginFrameMute", { plugin, muted });
      return Promise.resolve(null);
    },
    pluginFramesMuteState: () =>
      Promise.resolve({ all: frameMute.all, plugins: [...frameMute.plugins].sort() }),
    // Child web view frames exist only in the macOS app; the mock always uses iframes.
    pluginFrameOpen: () => fail("notImplemented", "plugin frames are iframes here"),
    pluginFrameBounds: () => fail("notImplemented", "plugin frames are iframes here"),
    pluginFramePost: () => fail("notImplemented", "plugin frames are iframes here"),
    pluginFrameFocus: () => fail("notImplemented", "plugin frames are iframes here"),
    pluginFrameClose: () => fail("notImplemented", "plugin frames are iframes here"),
    stageActivities: () => Promise.resolve([]),
    stageJoin: () => Promise.resolve(null),
    stageLeave: () => Promise.resolve(null),
    stageVisibility: () => Promise.resolve(null),
    appMenu: () => Promise.resolve([]),
    appMenuActivate: () => Promise.resolve(null),
    pluginUiEvent: () => fail("invalidInput", "the plugin is not running"),
    pluginsMentioned: () => Promise.resolve(null),
    pluginsReplayChat: () => Promise.resolve(null),
    pluginCommands: () => Promise.resolve([]),
    pluginRunCommand: () => Promise.resolve("unknown"),

    // packet inspector
    packetCaptureSet: (enabled) => {
      inspector.set(enabled);
      return Promise.resolve(null);
    },
    packetCaptureBackground: (enabled) => {
      inspector.setBackground(enabled);
      return Promise.resolve(null);
    },
    packetCapturePoll: (after) => Promise.resolve(inspector.poll(after)),
    packetCaptureClear: () => {
      inspector.clear();
      return Promise.resolve(null);
    },
    packetCaptureExport: () => Promise.resolve(true),
    // The mock has no second window; the inspector page opens with `?window=packet-inspector`.
    packetInspectorOpen: () => Promise.resolve(null),
    packetInspectorClose: () => Promise.resolve(null),
    packetInspectorShare: (view) => {
      inspectorView = view;
      emit("inspectorViewChanged", { view });
      return Promise.resolve(null);
    },
    packetInspectorView: () => Promise.resolve(inspectorView),
    licencesOpen: () => Promise.resolve(null),
    licencesClose: () => Promise.resolve(null),
    changelogOpen: () => Promise.resolve(null),
    changelogClose: () => Promise.resolve(null),
    // The mock has no second window; the pop-out page opens with `?window=media-popout&kind=…`.
    mediaPopoutOpen: (kind, target, _title, onTop) => {
      popouts.open(kind, target, onTop);
      return Promise.resolve(null);
    },
    mediaPopoutClose: (kind) => {
      popouts.close(kind);
      return Promise.resolve(null);
    },
    mediaPopoutSetOnTop: (kind, on) => {
      popouts.setOnTop(kind, on);
      return Promise.resolve(null);
    },
    mediaPopoutSetTitle: () => Promise.resolve(null),
    mediaPopoutState: () => Promise.resolve(popouts.state()),
    whatsNewMarkSeen: () => {
      settings = { ...settings, whatsNewSeen: "0.0.0-mock" };
      return Promise.resolve(null);
    },
    windowLookShare: (look) => {
      windowLook = look;
      emit("windowLookChanged", { look });
      return Promise.resolve(null);
    },
    windowLook: () => Promise.resolve(windowLook),

    // diagnostics
    diagnosticsSave: () => Promise.resolve(true),
    // Crash reports (#568), seeded through `MockOptions.crashReports`.
    crashList: () => Promise.resolve([...crashReports]),
    crashTakeUnseen: () => {
      const unseen = crashReports.filter((r) => !crashSeen.has(r.id));
      for (const r of crashReports) crashSeen.add(r.id);
      return Promise.resolve(unseen);
    },
    crashRead: (id: string) => {
      const report = crashReports.find((r) => r.id === id);
      if (report === undefined)
        return Promise.reject(new EngineError("notFound", "no such crash report"));
      return Promise.resolve(
        `Mumcord crash report\nversion: ${report.version}\ncause: ${report.cause}\n`,
      );
    },
    crashDelete: (id: string) => {
      const at = crashReports.findIndex((r) => r.id === id);
      if (at >= 0) crashReports.splice(at, 1);
      return Promise.resolve(null);
    },
    crashDeleteAll: () => {
      crashReports.length = 0;
      return Promise.resolve(null);
    },
    crashExport: () => Promise.resolve(null),
    crashUpload: (id: string) => {
      const report = crashReports.find((r) => r.id === id);
      if (report !== undefined) report.uploaded = true;
      return Promise.resolve(null);
    },
    crashUploadPreview: (id: string, comment: string) => {
      const report = crashReports.find((r) => r.id === id);
      const base = `Mumcord crash report\nversion: ${report?.version ?? ""}\n`;
      return Promise.resolve(
        comment.trim() === "" ? base : `${base}\ncomment:\n${comment.trim()}\n`,
      );
    },
    crashOpenFolder: () => Promise.resolve(null),
    logOpenFolder: () => Promise.resolve(null),
    logText: (whole: boolean) =>
      Promise.resolve(whole ? "mock log line 1\nmock log line 2" : "mock log line 2"),
    appInfo: () =>
      Promise.resolve(
        demo
          ? {
              version: "0.3.0",
              packageVersion: "0.3.0",
              os: "Linux x86_64",
              appimage: false,
              portable: false,
              distro: null,
              limits: [],
              session: null,
            }
          : {
              version: "0.0.0-mock",
              packageVersion: "0.0.0-mock",
              os: "mock",
              appimage: false,
              portable: false,
              distro: null,
              limits: [],
              session: null,
            },
      ),

    // message notifications: same decision as the engine (src-tauri/src/notifications.rs)
    notifyMessage: (notice) => {
      if (dndActive()) return Promise.resolve("none");
      const { events } = settings;
      // Same choice as the engine: the ping replaces the message sound (gating by chat omitted).
      if (notice.mention && hasSound(events.mention.with)) messageSounds.push("mention");
      else if (hasSound(events.message.with)) messageSounds.push("message");
      const choice =
        notice.mention && hasNotification(events.mention.with) ? events.mention : events.message;
      const outcome = windowFocused && notice.onScreen ? "none" : outcomeOf(choice, windowFocused);
      if (outcome === "desktop") desktopNotices.push(notice);
      return Promise.resolve(outcome);
    },
    notifyActivity: (notice) => {
      if (dndActive()) return Promise.resolve("none");
      const choice =
        notice.event === null ? settings.events.message : settings.events[notice.event];
      const outcome = outcomeOf(choice, windowFocused);
      if (outcome === "desktop") activityNotices.push(notice);
      return Promise.resolve(outcome);
    },
    notificationDismiss: () => Promise.resolve(null),
    trayAttentionSet: () => Promise.resolve(null),
    pluginDetailsOpen: () => Promise.resolve(null),
    dndState: () => Promise.resolve(dnd),
    dndSet: (on) => setDnd({ ...dnd, manual: on }),
    readAloudSay: (line) => Promise.resolve(sayMock(line.id)),
    readAloudTest: () => Promise.resolve(),
    readAloudSkip: () => {
      nextReading();
      return Promise.resolve();
    },
    readAloudStopAll: () => {
      reading = { ...reading, waiting: [] };
      nextReading();
      return Promise.resolve();
    },
    readAloudCheck: () =>
      Promise.resolve({
        status: readAloudStatus(),
        voices: [
          { id: "mock-de", name: "Anna", language: "de-DE" },
          { id: "mock-en-gb", name: "Daniel", language: "en-GB" },
          { id: "mock-en-us", name: "Samantha", language: "en-US" },
        ],
        screenReader: false,
      }),
    readAloudStatus: () => Promise.resolve(readAloudStatus()),
    dndSetFollowSystem: (on) => setDnd({ ...dnd, followSystem: on }),

    // Epic 2 contract, not built in the engine yet.
    serverSetAlwaysConnect: (serverId, enabled) => {
      requireServer(serverId);
      const marked = servers.filter((s) => s.alwaysConnectAtStart && s.id !== serverId).length;
      if (enabled && marked >= settings.maxConnectedServers) {
        fail(
          "serverLimitReached",
          `at most ${String(settings.maxConnectedServers)} servers can be connected at the same time`,
        );
      }
      servers = servers.map((s) =>
        s.id === serverId ? { ...s, alwaysConnectAtStart: enabled } : s,
      );
      return Promise.resolve({ ...requireServer(serverId) });
    },
    serverSetNotificationsMuted: (serverId, muted) => {
      requireServer(serverId);
      servers = servers.map((s) => (s.id === serverId ? { ...s, notificationsMuted: muted } : s));
      return Promise.resolve({ ...requireServer(serverId) });
    },
    serverSetGroupMentionsMuted: (serverId, muted) => {
      requireServer(serverId);
      servers = servers.map((s) => (s.id === serverId ? { ...s, groupMentionsMuted: muted } : s));
      return Promise.resolve({ ...requireServer(serverId) });
    },
    serverSetP2pModeOverride: (serverId, mode) => {
      requireServer(serverId);
      servers = servers.map((s) => (s.id === serverId ? { ...s, p2pModeOverride: mode } : s));
      return Promise.resolve({ ...requireServer(serverId) });
    },
    serverSetIdentity: (serverId, identityId) =>
      Promise.resolve({ ...setIdentityOfServer(serverId, identityId) }),
    serverTestConnection: (input) => {
      if (input.address.trim() === "") fail("invalidInput", "address is required");
      if (input.port === 0) fail("invalidInput", "port is required");
      if (input.username.trim() === "") fail("invalidInput", "username is required");
      const server = input.serverId === null ? null : requireServer(input.serverId);
      // The mock knows one reachable server; anything else is unreachable.
      if (!["localhost", "127.0.0.1"].includes(input.address.trim()))
        fail("serverUnreachable", "unreachable in the mock");
      if (input.password.kind === "set" && input.password.value === "wrong")
        fail("wrongPassword", "wrong password");
      const certificate =
        server === null ? "unknown" : certPrompts.has(server.id) ? "changed" : "trusted";
      return Promise.resolve({
        pingMs: 12,
        version: "1.5.0",
        fingerprint: MOCK_FINGERPRINT,
        certificate,
      });
    },
    serverSetTheme: (serverId, themeId) => {
      requireServer(serverId);
      const theme = themeId?.trim() ? themeId.trim() : null;
      servers = servers.map((s) => (s.id === serverId ? { ...s, themeId: theme } : s));
      return Promise.resolve({ ...requireServer(serverId) });
    },
    fullImageCancel: () => Promise.resolve(null),
    historyImageLoad: () => Promise.resolve(null),
    filesAvailability: () => Promise.resolve(null),
    filesChipAdd: (path) => {
      const chip: FileChip = {
        id: nextChipId++,
        name: path.split(/[\\/]/).pop() ?? path,
        size: 1024,
        state: { kind: "ready" },
      };
      return Promise.resolve(chip);
    },
    filesPick: () => Promise.resolve([]),
    filesChipRemove: () => Promise.resolve(undefined),
    filesSend: () => Promise.resolve([]),
    filesStop: () => Promise.resolve(undefined),
    filesCard: () => Promise.resolve(null),
    filesDownload: () => Promise.resolve(null),
    filesCancel: () => Promise.resolve(undefined),
    filesSaveFolder: () => Promise.resolve("~/Downloads/Mumcord"),
    filesSaveFolderChoose: () => Promise.resolve(null),
    recordingFolder: () => Promise.resolve("~/Music/Mumcord recordings"),
    recordingFolderChoose: () => Promise.resolve(null),
    recordingFolderReset: () => Promise.resolve("~/Music/Mumcord recordings"),
    recordingStart: (mode) => {
      // The mock records nothing; it only runs the strip's clock (spec 26).
      recordingPerPerson = mode === "perPerson";
      const started = Date.now();
      const tick = () => {
        emit("recordingChanged", {
          status: {
            elapsedMs: Date.now() - started,
            bytes: 0,
            slowDisk: false,
            reconnecting: false,
            tooManyPeople: false,
          },
        });
      };
      recordingTimer = window.setInterval(tick, 1000);
      tick();
      return Promise.resolve({ Ok: null });
    },
    recordingStop: () => {
      window.clearInterval(recordingTimer);
      emit("recordingChanged", { status: null });
      emit("recordingSaved", {
        end: { kind: "stopped" },
        folderName: "Mumcord Test",
        channel: "Lobby",
        durationMs: 2_530_000,
        bytes: 39_845_888,
        // Per person: the user, Jonas and Mira in the Lobby.
        files: recordingPerPerson ? 3 : 1,
        perPerson: recordingPerPerson,
        lostAudio: false,
      });
      return Promise.resolve(null);
    },
    recordingStatus: () => Promise.resolve(null),
    recordingRepair: () => Promise.resolve([]),
    recordingOpenFolder: () => Promise.resolve(null),
    filesOpen: () => Promise.resolve(null),
    filesOpenFolder: () => Promise.resolve(null),
    banListOpen: (serverId) => {
      if (!banLists.has(serverId)) banLists.set(serverId, seedBans());
      return Promise.resolve([...(banLists.get(serverId) ?? [])]);
    },
    banListSave: (serverId, changes, force) => {
      // The mock applies the same rule as the engine: the server takes the whole list (FR-10.66).
      const list = [...(banLists.get(serverId) ?? seedBans())];
      if (!force) {
        const moved = changes.find(
          (change) => change.kind !== "add" && !list.some((e) => e.key === change.key),
        );
        if (moved && moved.kind !== "add") {
          return Promise.resolve({ kind: "conflict", key: moved.key, fresh: list });
        }
      }
      for (const change of changes) {
        if (change.kind === "add") {
          list.push({
            key: `${change.address}/${String(change.mask)}|${change.hash ?? ""}`,
            name: change.name,
            certHash: change.hash,
            address: change.address,
            mask: change.mask,
            reason: change.reason,
            start: new Date().toISOString(),
            durationSecs: change.duration,
            expired: false,
          });
          continue;
        }
        const entry = list.find((e) => e.key === change.key);
        if (!entry) continue;
        if (change.kind === "edit") {
          entry.reason = change.reason;
          entry.durationSecs = change.duration;
        } else {
          list.splice(list.indexOf(entry), 1);
        }
      }
      banLists.set(serverId, list);
      return Promise.resolve({ kind: "saved", entries: list });
    },
    banListClose: (serverId) => {
      banLists.delete(serverId);
      return Promise.resolve(null);
    },
    personTarget: (serverId, session) => {
      const target = personTargetFor(serverId, session);
      if (!target) return fail("notFound", "the person is not on this server");
      if (!target.canKick && !target.canBan) {
        return fail("permissionDenied", "kick or ban right in the root channel");
      }
      return Promise.resolve(target);
    },
    personKick: (serverId, session, reason) => {
      const outcome = checkAction(serverId, session, "kick");
      if (outcome === "denied") return fail("permissionDenied", "kick right in the root channel");
      if (outcome === "self") return fail("invalidInput", "kicking yourself is not offered");
      removePerson(serverId, session, false);
      // A send the server confirms is one it answers with the person's removal (issue #253).
      return Promise.resolve(reason ? "confirmed" : "unconfirmed");
    },
    personBan: (serverId, session, input) => {
      const target = personTargetFor(serverId, session);
      if (!target) return fail("notFound", "the person is not on this server");
      if (!target.canBan) return fail("permissionDenied", "ban right in the root channel");
      const outcome = checkAction(serverId, session, "ban");
      if (outcome === "denied") return fail("permissionDenied", "ban right in the root channel");
      if (!input.byCert && !input.byIp)
        return fail("invalidInput", "at least one target must stay on");
      if (input.quick) {
        removePerson(serverId, session, true);
        return Promise.resolve({ kind: "quickBanned" });
      }
      const list = [...(banLists.get(serverId) ?? seedBans())];
      if (!input.byIp) {
        // The certificate alone is the server's own ban, as the engine sends it (issue #963).
        if (!target.certOnlyBan) {
          return fail("invalidInput", "this server cannot ban the certificate alone");
        }
        if (target.certHash === null) {
          return fail("invalidInput", "this person has no certificate");
        }
        // Mumble 1.6 reports arbitrary values for the address and the prefix length of such an
        // entry; the mock copies that with a documentation address.
        const stray = { address: "2001:db8::1", mask: 2_411_028_720 };
        list.push({
          key: `${stray.address}/${String(stray.mask)}|${target.certHash}`,
          name: nameOf(serverId, session),
          certHash: target.certHash,
          ...stray,
          reason: input.reason ?? null,
          start: new Date().toISOString(),
          durationSecs: 0,
          expired: false,
        });
        banLists.set(serverId, list);
        removePerson(serverId, session, true);
        return Promise.resolve({ kind: "quickBanned" });
      }
      const cert = input.byCert ? (target.certHash ?? "") : "";
      const key = `${target.address ?? ""}/${String(input.mask)}|${cert}`;
      const existing = list.find((entry) => entry.key === key);
      if (
        existing &&
        !input.force &&
        (existing.reason !== (input.reason ?? null) || existing.durationSecs !== input.duration)
      ) {
        return Promise.resolve({ kind: "conflict", key, fresh: list });
      }
      // The engine always applies its own change to the fresh copy (FR-10.66), so a second entry
      // with the same key is what "Save mine anyway" sends.
      {
        list.push({
          key,
          name: nameOf(serverId, session),
          certHash: cert === "" ? null : cert,
          address: target.address ?? "",
          mask: input.mask,
          reason: input.reason ?? null,
          start: new Date().toISOString(),
          durationSecs: input.duration,
          expired: false,
        });
        banLists.set(serverId, list);
      }
      if (input.removeNow) removePerson(serverId, session, true);
      return Promise.resolve({ kind: "saved", key, removed: input.removeNow });
    },
    registeredUsersOpen: (serverId) => {
      const snapshot = sessions.get(serverId)?.snapshot;
      const root = snapshot?.channels.find((c) => c.id === 0);
      if (root && !root.permissions.register) {
        return fail("permissionDenied", "register right in the root channel");
      }
      return Promise.resolve(registeredList(serverId));
    },
    registeredUserRename: (serverId, userId, name) => {
      const snapshot = sessions.get(serverId)?.snapshot;
      const wanted = name.trim();
      const list = registeredList(serverId);
      const entry = list.find((candidate) => candidate.userId === userId);
      if (!entry) return fail("notFound", "the account is not on the list");
      // The mock copies the measured server: a name another account holds is taken without a
      // refusal, and the list still shows the old name (issue #256).
      if (list.some((candidate) => candidate.userId !== userId && candidate.name === wanted)) {
        return Promise.resolve({ kind: "kept", entries: registeredList(serverId) });
      }
      const person = snapshot?.users.find((u) => u.name === entry.name);
      if (person) {
        // An account someone is using now: the tree shows the new name too, as a server would.
        updateUser(person.session, { name: wanted });
        registeredIds.set(wanted, userId);
      }
      const offline = registeredOffline.get(serverId) ?? seedRegistered();
      const stored = offline.find((candidate) => candidate.userId === userId);
      if (stored) stored.name = wanted;
      return Promise.resolve({ kind: "saved", entries: registeredList(serverId) });
    },
    registeredUserUnregister: (serverId, userId) => {
      const snapshot = sessions.get(serverId)?.snapshot;
      const entry = registeredList(serverId).find((candidate) => candidate.userId === userId);
      if (!entry) return fail("notFound", "the account is not on the list");
      const removed = registeredRemoved.get(serverId) ?? new Set<number>();
      removed.add(userId);
      registeredRemoved.set(serverId, removed);
      // The person can still connect, but as a guest: their registration is off the account.
      const person = snapshot?.users.find((u) => u.name === entry.name);
      if (person) updateUser(person.session, { registered: false });
      return Promise.resolve({ kind: "saved", entries: registeredList(serverId) });
    },
    registeredUserGroups: (serverId, userId) => {
      registeredList(serverId);
      return Promise.resolve(groupsFor(userId));
    },
    // Closing the tab forgets nothing here: the mock stands for the server, which keeps its
    // accounts; FR-10.63 is about what Mumcord itself stores.
    registeredUsersClose: () => Promise.resolve(null),
    personActionClose: (serverId) => {
      personTargets.delete(serverId);
      return Promise.resolve(null);
    },
    // Epic 4, issue #378: the actions a built-in admin command runs. Like the engine, the mock
    // checks the right the server would check and answers with the person's new state.
    personSetServerMute: (serverId, session, muted) => {
      requireSession(serverId);
      return adminStateChange(
        session,
        "muteDeafen",
        { serverMute: muted },
        "this person is in the channel",
      );
    },
    personSetServerDeafen: (serverId, session, deaf) => {
      requireSession(serverId);
      // Deafening always mutes too, as a standard server does (spec 10, A5).
      return adminStateChange(
        session,
        "muteDeafen",
        deaf ? { serverDeaf: true, serverMute: true } : { serverDeaf: false },
        "this person is in the channel",
      );
    },
    personSetPrioritySpeaker: (serverId, session, priority) => {
      requireSession(serverId);
      return adminStateChange(
        session,
        "muteDeafen",
        { prioritySpeaker: priority },
        "this person is in the channel",
      );
    },
    personRegister: (serverId, session) => {
      requireSession(serverId);
      const user = requireUser(session);
      if (user.registered) return fail("invalidInput", "this person is registered already");
      if (requireSnapshot().selfSession === session) {
        return fail("invalidInput", "this action never offers yourself");
      }
      // Register others is a root-channel right, unlike mute and move which the person's own
      // channel decides (FR-10.20).
      if (!requireChannel(0).permissions.register) {
        return fail("permissionDenied", "register right in the root channel");
      }
      if (!user.certHash) return fail("invalidInput", "registering needs a client certificate");
      // The account takes the name they are here under, and appears in the list at once (#256).
      registeredRemoved.get(serverId)?.delete(idOfAccount(user.name));
      updateUser(session, { registered: true });
      return Promise.resolve("confirmed");
    },
    personMoveAll: (serverId, channelId) => {
      const snap = requireSession(serverId);
      const own = snap.users.find((user) => user.session === snap.selfSession);
      if (own === undefined) return fail("notConnected", "the mock is not in a channel");
      const source = requireChannel(own.channelId);
      const people = snap.users
        .filter((user) => user.channelId === own.channelId)
        .map((user) => user.session);
      const total = people.length;
      if (own.channelId === channelId || total === 0) {
        return Promise.resolve({ kind: "done", moved: 0, total });
      }
      requireChannel(channelId);
      if (!source.permissions.moveUsers) {
        return fail("permissionDenied", "move right in this channel");
      }
      for (const session of people) updateUser(session, { channelId });
      const moved = people.filter((session) => requireUser(session).channelId === channelId).length;
      return Promise.resolve({ kind: "done", moved, total });
    },
    userStatsWatch: () => Promise.resolve(null),
    triggerContextAction: (serverId, key, target) =>
      Promise.resolve(triggerContextAction(serverId, key, target)),
    p2pConsentDecide: (allow) => {
      settings = { ...settings, allowDirectConnections: allow ? "yes" : "no" };
      return Promise.resolve(null);
    },
    // Demo only, for screenshots: Maya (session 2) is reached through the relay, Jonas
    // (session 5) directly. Priya (session 7), whose share the media views show, is reached
    // directly as well, so the path the share view names matches its own chip: media goes over a
    // direct connection today (FR-2.46).
    p2pLink: (_serverId, session) =>
      Promise.resolve(
        !demo
          ? null
          : session === 2
            ? { path: "relayTcp", ipHidden: true }
            : session === 5 || session === mediaDemo.share?.session
              ? { path: "direct", ipHidden: false }
              : null,
      ),
    relayInfo: (serverId) => Promise.resolve(relayOf(serverId)),
    relayTrustNew: (serverId) => {
      setRelay(serverId, { ...relayOf(serverId), status: { kind: "available" } });
      return Promise.resolve(null);
    },
    relayKeepBlocked: (serverId) => {
      setRelay(serverId, {
        ...relayOf(serverId),
        status: { kind: "untrusted", keptBlocked: true },
      });
      return Promise.resolve(null);
    },
    relayForget: (serverId) => {
      setRelay(serverId, NO_RELAY);
      return Promise.resolve(null);
    },
    companionUpdates: (serverId) => Promise.resolve(companionUpdates.get(serverId) ?? []),
    companionUpdatesDismiss: (serverId) => {
      // Like the app: the notice goes, the hints in the server info stay.
      const companions = (companionUpdates.get(serverId) ?? []).map((update) => ({
        ...update,
        notice: false,
      }));
      companionUpdates.set(serverId, companions);
      emit("companionUpdatesChanged", { serverId, companions });
      return Promise.resolve(null);
    },
    // watch party: only the user's own party; other people's actions come from `mock.emit`.
    watchPartyStart: (serverId, videoId) => {
      const party: WatchParty = {
        channelId: requireUser(SELF_SESSION).channelId,
        videoId,
        playing: true,
        positionMs: 0,
        participants: [SELF_SESSION],
        lastAction: null,
        joined: true,
        currentEntry: 0,
        playlist: [],
        skippedBy: null,
        positions: [],
        host: SELF_SESSION,
        history: [],
      };
      watchParties.set(serverId, party);
      emit("watchPartyChanged", { serverId, party });
      return Promise.resolve(party);
    },
    watchPartyJoin: (serverId) => {
      const current = watchParties.get(serverId);
      if (!current) fail("notFound", "no watch party in this channel");
      const party: WatchParty = {
        ...current,
        joined: true,
        participants: [...new Set([...current.participants, SELF_SESSION])],
      };
      watchParties.set(serverId, party);
      emit("watchPartyChanged", { serverId, party });
      return Promise.resolve(party);
    },
    watchPartyCommand: (serverId, command) => {
      const current = watchParties.get(serverId);
      if (!current?.joined) fail("notFound", "no watch party in this channel");
      const party: WatchParty = {
        ...current,
        playing: command.kind === "seek" ? current.playing : command.kind === "play",
        positionMs: command.positionMs,
        lastAction: { session: SELF_SESSION, command },
        skippedBy: null,
      };
      watchParties.set(serverId, party);
      emit("watchPartyChanged", { serverId, party });
      return Promise.resolve(null);
    },
    watchPartyGet: (serverId) => Promise.resolve(watchParties.get(serverId) ?? mediaDemo.party),
    watchPartyAdd: (serverId, videoId) => {
      const current = watchParties.get(serverId);
      if (!current?.joined) fail("notFound", "no watch party in this channel");
      if (current.playlist.length >= 50) fail("invalidInput", "the playlist is full");
      const id = nextPlaylistEntry++;
      changeParty(serverId, {
        ...current,
        playlist: [
          ...current.playlist,
          { id, videoId, addedBy: SELF_SESSION, addedByName: requireUser(SELF_SESSION).name },
        ],
      });
      return Promise.resolve(id);
    },
    watchPartyRemove: (serverId, entry) => {
      const current = watchParties.get(serverId);
      if (!current?.joined) fail("notFound", "no watch party in this channel");
      changeParty(serverId, {
        ...current,
        playlist: current.playlist.filter((e) => e.id !== entry),
      });
      return Promise.resolve(null);
    },
    watchPartyMove: (serverId, entry, index) => {
      const current = watchParties.get(serverId);
      if (!current?.joined) fail("notFound", "no watch party in this channel");
      const moved = current.playlist.find((e) => e.id === entry);
      if (!moved) fail("notFound", "no such playlist entry");
      const playlist = current.playlist.filter((e) => e.id !== entry);
      playlist.splice(index, 0, moved);
      changeParty(serverId, { ...current, playlist });
      return Promise.resolve(null);
    },
    // The past the mock keeps for itself, the same ten entries the engine remembers (issue #163).
    watchPartyNext: (serverId, from, skip) => {
      const current = watchParties.get(serverId);
      if (!current?.joined) fail("notFound", "no watch party in this channel");
      const [next, ...rest] = current.playlist;
      if (current.currentEntry !== from || next === undefined) return Promise.resolve(null);
      changeParty(serverId, {
        ...current,
        videoId: next.videoId,
        currentEntry: next.id,
        playing: true,
        positionMs: 0,
        lastAction: null,
        skippedBy: skip ? SELF_SESSION : null,
        playlist: rest,
        history: [...current.history, { id: from, videoId: current.videoId }].slice(-10),
      });
      return Promise.resolve(null);
    },
    watchPartyPrevious: (serverId) => {
      const current = watchParties.get(serverId);
      if (!current?.joined) fail("notFound", "no watch party in this channel");
      if (current.history.length === 0) fail("invalidInput", "nothing has played yet");
      const history = [...current.history];
      const item = history.pop();
      if (item === undefined) fail("invalidInput", "nothing has played yet");
      changeParty(serverId, {
        ...current,
        videoId: item.videoId,
        currentEntry: item.id,
        playing: true,
        positionMs: 0,
        lastAction: null,
        skippedBy: null,
        history,
      });
      return Promise.resolve(null);
    },
    // No loopback server in the browser: the page URLs only let the player frames mount.
    watchPartyReport: () => Promise.resolve(null),
    screenShareQuality: (serverId) => {
      // The mock's fictional share carries the fictional figures, so the media views show numbers.
      return Promise.resolve(mediaDemo.share !== null && serverId === 1 ? mediaDemo.quality : null);
    },
    screenShareSetQuality: () => Promise.resolve(null),
    screenFrameAck: () => Promise.resolve(null),
    // The "Viewers get" line of the start dialog; the mock always has a relay with fan-out.
    screenSharePreview: (_serverId, choice, codec) => {
      const small = choice.resolution === "720";
      const fps = choice.fps === "60" ? 60 : 30;
      return Promise.resolve({
        quality: `${small ? "720p" : "1080p"}${String(fps)}`,
        width: small ? 1280 : 1920,
        height: small ? 720 : 1080,
        fps,
        kbps: codec === "vp9" ? 4500 : 3000,
        encoder: { codec: codec === "vp9" ? "vp9" : "av1", gpu: codec === "vp9" ? null : "nvidia" },
        softwareWarning: false,
        av1Skipped: null,
        path: { kind: "broadcast", maxViewers: 20 },
        cpuCores: codec === "vp9" ? { used: 4, total: 8 } : null,
      });
    },
    // The mock never switches the encoder on its own, so there is nothing to undo.
    screenShareUndoEncoderSwitch: () => Promise.reject(new Error("the share offers no undo")),
    screenEncoderStatus: () => Promise.resolve(encoderStatus),
    screenEncoderCheckAgain: () => {
      encoderStatus = { ...encoderStatus, checking: true };
      emit("screenEncoderStatusChanged", { status: encoderStatus });
      setTimeout(() => {
        encoderStatus = { ...encoderStatus, checking: false };
        emit("screenEncoderStatusChanged", { status: encoderStatus });
      }, 800);
      return Promise.resolve();
    },
    screenEncoderPrepare: () => Promise.resolve(),
    // The mock has no capture, so the bar shows its own placeholder picture.
    screenShareThumbnail: (serverId) => {
      if (!ownShares.has(serverId)) return Promise.resolve(null);
      return Promise.resolve({ width: 320, height: 180, dataUrl: DEMO_PHOTO });
    },
    screenShareWatchStats: (_serverId, session) => {
      if (mediaDemo.share !== null && mediaDemo.share.session === session) {
        return Promise.resolve({ path: "direct", rms: 0.42 });
      }
      return Promise.resolve(null);
    },
    watchPartyPlayerUrl: () =>
      Promise.resolve("http://localhost:43215/0123456789abcdef0123456789abcdef/player.html"),
    embedPlayerOpen: () =>
      Promise.resolve("http://localhost:43215/0123456789abcdef0123456789abcdef/embed.html"),
    embedPlayerClose: () => Promise.resolve(null),
    watchPartyLeave: (serverId) => {
      watchParties.delete(serverId);
      emit("watchPartyChanged", { serverId, party: null });
      return Promise.resolve(null);
    },
    // The browser has no system picker: starting shares at once, without video.
    screenShareStart: (serverId, withSound) => {
      if (ownShares.has(serverId)) fail("invalidInput", "already sharing on this server");
      changeOwnShare(serverId, {
        session: SELF_SESSION,
        paused: false,
        sound: withSound,
        soundAvailable: withSound,
        soundMode: withSound ? "desktop" : "none",
        soundApp: null,
        soundReason: withSound ? null : "off",
        soundChoice: null,
        kind: null,
        title: null,
        elapsedMs: 0,
        viewers: [],
        blocked: null,
        relayReason: null,
      });
      return Promise.resolve(null);
    },
    screenShareStop: (serverId) => {
      requireOwnShare(serverId);
      changeOwnShare(serverId, null);
      return Promise.resolve(null);
    },
    screenShareSetPaused: (serverId, paused) => {
      changeOwnShare(serverId, { ...requireOwnShare(serverId), paused });
      return Promise.resolve(null);
    },
    screenShareSetSoundLevel: () => Promise.resolve(null),
    otherAppsAvailability: () =>
      Promise.resolve(mockOtherAppsUnavailable ? "notOnThisSystem" : "available"),
    otherAppsRunning: () => Promise.resolve(mockOtherAppsUnavailable ? [] : MOCK_RUNNING_APPS),
    // The mock plays no sound and changes no other app.
    otherAppsSetTalking: () => Promise.resolve(null),
    screenShareSoundSupport: () => Promise.resolve(null),
    screenShareSoundApps: () => Promise.resolve(MOCK_SOUND_APPS.map((a) => ({ ...a }))),
    screenShareChooseSound: (serverId, app) => {
      const own = requireOwnShare(serverId);
      if (own.soundChoice === null) fail("invalidInput", "no sound choice is asked");
      const chosen = app === null ? undefined : MOCK_SOUND_APPS.find((a) => a.id === app);
      if (app !== null && chosen === undefined) fail("notFound", "that app no longer plays sound");
      changeOwnShare(serverId, {
        ...own,
        sound: chosen !== undefined,
        soundAvailable: chosen !== undefined,
        soundMode: chosen === undefined ? "none" : "app",
        soundApp: chosen?.name ?? null,
        soundReason: chosen === undefined ? "notChosen" : null,
        soundChoice: null,
      });
      return Promise.resolve(null);
    },
    screenShareSetSound: (serverId, enabled) => {
      const own = requireOwnShare(serverId);
      changeOwnShare(serverId, {
        ...own,
        sound: enabled && own.soundAvailable,
        soundReason: own.soundAvailable ? (enabled ? null : "off") : own.soundReason,
      });
      return Promise.resolve(null);
    },
    screenShareList: (serverId) => {
      const own = ownShares.get(serverId);
      const others = mediaDemo.share !== null && serverId === 1 ? [mediaDemo.share] : [];
      return Promise.resolve((own ? [own] : []).concat(others));
    },
    // The mock cannot send frames, so watching only acknowledges the request; the UI shows
    // `mediaDemo.picture` as the picture. Test data, nothing else.
    screenShareWatch: (_serverId, session) => {
      if (mediaDemo.share === null || mediaDemo.share.session !== session) {
        return notImplemented("screenShareWatch");
      }
      return Promise.resolve(null);
    },
    screenShareBlock: (serverId) => Promise.resolve(shareStartBlock(serverId)),
    screenShareUnwatch: () => notImplemented("screenShareUnwatch"),
    screenShareFramesAttach: (_serverId, session) => {
      if (mediaDemo.share === null || mediaDemo.share.session !== session) {
        return notImplemented("screenShareFramesAttach");
      }
      return Promise.resolve(null);
    },
    // Viewer-side choices for the demo share: nothing to decode or thin out in the mock.
    screenShareSetDecodeCodecs: () => Promise.resolve(null),
    screenShareSetViewerFps: () => Promise.resolve(null),
    screenShareRequestKeyframe: () => notImplemented("screenShareRequestKeyframe"),
    updateStatus: () => Promise.resolve(updater.status()),
    updateCheckNow: () => Promise.resolve(updater.checkNow()),
    updateDownload: () => {
      updater.download();
      return Promise.resolve(null);
    },
    updateCancel: () => {
      updater.cancel();
      return Promise.resolve();
    },
    updateRestart: () => {
      updater.restart();
      return Promise.resolve(null);
    },
    appimageMenuEntryAdd: () => Promise.resolve(null),
    // Nobody has the removed window overlay switched on in the browser mock.
    windowOverlayNoticePending: () => Promise.resolve(false),
    windowOverlayNoticeDismiss: () => Promise.resolve(null),
    audioDeviceNoticePending: () => Promise.resolve(false),
    audioDeviceNoticeDismiss: () => Promise.resolve(null),
    cameraUnavailable: () => Promise.resolve(null),
    lockScreen: () => Promise.resolve(null),
    // Nobody else has a camera in the browser mock until a test or the demo sets the room.
    cameraRoom: (serverId) => Promise.resolve(cameraRoomOf(serverId)),
    cameraRoomSetOpen: (serverId, open) => {
      setCameraRoomView({ ...cameraRoomOf(serverId), open });
      return Promise.resolve();
    },
    cameraRoomSetVideosHidden: () => Promise.resolve(),
    cameraTileSetHidden: (serverId, sharer, hidden) => {
      const room = cameraRoomOf(serverId);
      setCameraRoomView({
        ...room,
        tiles: room.tiles.map((tile) =>
          tile.sharer === sharer ? { ...tile, hidden, state: hidden ? "hidden" : "playing" } : tile,
        ),
      });
      return Promise.resolve();
    },
    cameraTileSetQuality: (serverId, sharer, quality) => {
      const room = cameraRoomOf(serverId);
      setCameraRoomView({
        ...room,
        tiles: room.tiles.map((tile) => (tile.sharer === sharer ? { ...tile, quality } : tile)),
      });
      return Promise.resolve();
    },
    cameraTileSetHeight: () => Promise.resolve(),
    cameraRequestKeyframe: () => Promise.resolve(),
    cameraFramesAttach: () => Promise.resolve(),
    cameraFramesDetach: () => Promise.resolve(),
    cameraSetDecodeCodecs: () => Promise.resolve(),
    ...camera,
    // A camera view set by a test (`mock.setCameraView`) wins over the camera mock's own state.
    cameraView: () => (ownCamera !== null ? Promise.resolve(ownCamera) : camera.cameraView()),
    cameraTurnOff: (serverId) => {
      if (ownCamera === null) return camera.cameraTurnOff(serverId);
      const own = ownCamera;
      ownCamera = null;
      emit("cameraChanged", { view: { ...offCamera, serverId: own.serverId } });
      return Promise.resolve();
    },
  };

  // Turns synchronous throws into rejections and applies injected failures.
  const guarded = Object.fromEntries(
    (Object.keys(commands) as CommandName[]).map((name) => {
      const impl = commands[name] as (...args: unknown[]) => Promise<unknown>;
      const run = async (...args: unknown[]): Promise<unknown> => {
        const injected = failures.get(name);
        if (injected) {
          failures.delete(name);
          throw new EngineError(injected.code, injected.message);
        }
        return impl(...args);
      };
      return [name, run];
    }),
  ) as EngineCommands;

  /**
   * The mock's stand-in for what the engine checks before a kick or a ban (issue #253): the rights
   * the root channel grants, and that nobody acts on themselves.
   */
  function checkAction(
    serverId: number,
    session: number,
    action: "kick" | "ban",
  ): "ok" | "self" | "denied" {
    const target = personTargetFor(serverId, session);
    if (!target) return "denied";
    if (sessions.get(serverId)?.snapshot?.selfSession === session) return "self";
    return action === "kick" && !target.canKick ? "denied" : "ok";
  }

  function nameOf(serverId: number, session: number): string | null {
    return sessions.get(serverId)?.snapshot?.users.find((u) => u.session === session)?.name ?? null;
  }

  /** Takes the person off the mock server, like a server that answers a kick with their removal. */
  function removePerson(serverId: number, session: number, ban: boolean): void {
    currentServerId = serverId;
    const actor = sessions.get(serverId)?.snapshot?.selfSession ?? null;
    mock.removeUser(session, { actor, ban });
  }

  /**
   * One change of another person's state, as the mock server answers it (issue #378): the right of
   * the channel they are in decides, yourself is never offered, and a change answers with the
   * person's new state — the `confirmed` the command's result line waits for.
   */
  function adminStateChange(
    session: number,
    right: "muteDeafen",
    patch: Partial<User>,
    why: string,
  ): Promise<PersonAction> {
    const user = requireUser(session);
    if (requireSnapshot().selfSession === session) {
      return fail("invalidInput", "this action never offers yourself");
    }
    if (!requireChannel(user.channelId).permissions[right]) {
      return fail("permissionDenied", `${right} right in the channel ${why}`);
    }
    updateUser(session, patch);
    return Promise.resolve("confirmed");
  }

  const mock: MockControls = {
    emit,
    setCameraRoom: (serverId, tiles, open) => {
      const room = cameraRoomOf(serverId);
      setCameraRoomView({ ...room, open: open ?? room.open, tiles });
    },
    setCameraView: (view) => {
      ownCamera = view;
      emit("cameraChanged", { view: view ?? { ...offCamera } });
    },
    failNext: (command, code, message = "injected failure") => {
      failures.set(command, { code, message });
    },
    requirePassword: (serverId, password) => {
      requiredPasswords.set(serverId, password);
    },
    requireCertTrust: (serverId, previousFingerprint) => {
      certPrompts.set(serverId, previousFingerprint ?? null);
    },
    offerHistory: (channelId, holderName, lines, botLimit = false) => {
      offeredHistory.set(channelId, { holderName, lines, botLimit });
    },
    offerSearchBot: (channelId, botName, lines, options = {}) => {
      searchBots.set(channelId, {
        botName,
        lines,
        delayMs: options.delayMs ?? 300,
        slow: options.slow ?? false,
        silent: options.silent ?? false,
      });
    },
    receivePmRequest: (senderSession, { chatRequest, note, messages = [] }) => {
      focused();
      const sender = requireUser(senderSession);
      const request: MessageRequest = {
        id: nextPmRequestId++,
        session: senderSession,
        name: sender.name,
        certHash: sender.certHash,
        chatRequest,
        note,
        messages: messages.map((body): ChatMessage => ({
          id: String(nextMessageId++),
          conversation:
            sender.certHash === null
              ? { kind: "privateSession", session: senderSession }
              : { kind: "private", certHash: sender.certHash },
          senderName: sender.name,
          senderCertHash: sender.certHash,
          senderSession,
          own: false,
          sentAt: new Date().toISOString(),
          body,
          dismissedPreviews: [],
          syncedFrom: null,
          passedOn: false,
          editedAt: null,
          deletedAt: null,
          quoteKeys: [],
          pending: null,
          reported: null,
          reactions: [],
          file: null,
        })),
        receivedAt: new Date().toISOString(),
      };
      const requests = pmRequestsOf(currentServerId);
      setPmRequests(currentServerId, { ...requests, incoming: [...requests.incoming, request] });
      return request;
    },
    receiveMessage: (conversation, body, senderSession, file) => {
      focused();
      const sender = requireUser(senderSession);
      // Like the engine (issue #140): private messages of blocked people are dropped, their
      // channel messages arrive without unread count.
      const blocked = isBlocked(currentServerId, sender);
      const message: ChatMessage = {
        id: String(nextMessageId++),
        conversation,
        senderName: sender.name,
        senderCertHash: sender.certHash,
        senderSession,
        own: false,
        sentAt: new Date().toISOString(),
        body,
        dismissedPreviews: [],
        syncedFrom: null,
        passedOn: false,
        editedAt: null,
        deletedAt: null,
        quoteKeys: [],
        pending: null,
        reported: null,
        reactions: [],
        file: file ?? null,
      };
      if (blocked && conversation.kind !== "channel") return message;
      store(message);
      emitServer("messageReceived", { message });
      if (blocked) return message;
      const snap = requireSnapshot();
      const followed =
        conversation.kind === "channel" && snap.followedChannelIds.includes(conversation.channelId);
      const inOwnChannel =
        conversation.kind === "channel" && conversation.channelId === selfUser().channelId;
      if (followed || inOwnChannel || conversation.kind !== "channel") {
        const key = conversationKey(conversation);
        const current = snap.unread.find((u) => conversationKey(u.conversation) === key);
        setUnread(conversation, (current?.count ?? 0) + 1);
      }
      return message;
    },
    setContextActions: (actions, serverId = currentServerId) => {
      setContextActions(serverId, actions);
    },
    contextActionClicks: () => [...contextActionClicks],
    loseConnection: () => {
      focused();
      const snap = requireSnapshot();
      setState({
        state: "reconnecting",
        serverId: snap.serverId,
        attempt: 1,
        maxAttempts: 10,
        nextRetrySecs: 2,
      });
    },
    completeReconnect: () => {
      focused();
      if (session()?.state.state !== "reconnecting") return;
      const snap = requireSnapshot();
      setState({ state: "connected", serverId: snap.serverId });
      emit("serverSynced", { snapshot: snap });
      sendWaitingChanges(snap.serverId);
    },
    setWhisperKeysUnavailable: (unavailable) => {
      whisperKeysUnavailable = unavailable;
    },
    setIncomingWhisper: (session, kind) => {
      emitServer("incomingWhisperChanged", { session, kind });
    },
    setTalking: (session, talking) => {
      focused();
      emitServer("talkStateChanged", { session, talking });
    },
    endListening: (channelId) => {
      const snap = requireSnapshot();
      snap.listenedChannels = snap.listenedChannels.filter((c) => c.channelId !== channelId);
      syncListeners(snap);
      emitServer("listenEnded", { channelId, channelName: requireChannel(channelId).name });
      emitServer("listenedChannelsChanged", { channels: snap.listenedChannels });
    },
    reportListenRestore: (count) => {
      emitServer("listenRestoreFailed", { count });
    },
    setConnectionStats: (stats) => {
      connectionStats = { ...connectionStats, ...stats };
    },
    offerRejoin: (serverId, channelPath) => {
      rejoinOffers.set(serverId, channelPath);
    },
    setWindowFocused: (focused) => {
      windowFocused = focused;
    },
    setSystemDnd: (system) => {
      void setDnd({ ...dnd, system });
    },
    setSystemEchoReferenceStatus: (status) => {
      forcedEchoReference = status;
      emit("systemEchoReferenceChanged", { status: echoReferenceStatus() });
    },
    desktopNotices: () => desktopNotices,
    activityNotices: () => activityNotices,
    messageSounds: () => messageSounds,
    removeUser: (session, by) => {
      focused();
      const snap = requireSnapshot();
      snap.users = snap.users.filter((u) => u.session !== session);
      emitServer("userRemoved", {
        session,
        actor: by?.actor ?? null,
        reason: null,
        ban: by?.ban ?? false,
      });
    },
    upsertUser: (user) => {
      focused();
      const snap = requireSnapshot();
      snap.users = [...snap.users.filter((u) => u.session !== user.session), user];
      emitServer("userUpserted", { user });
    },
    setPersonTarget: (serverId, session, patch) => {
      const byServer = personTargets.get(serverId) ?? new Map<number, PersonTarget>();
      const current = personTargetFor(serverId, session);
      byServer.set(session, {
        ...(current ?? {
          session,
          address: null,
          onlineSecs: null,
          banListReadable: false,
          certHash: null,
          canKick: false,
          canBan: false,
          certOnlyBan: splitsBanTargets,
        }),
        ...patch,
      });
      personTargets.set(serverId, byServer);
    },
    lockChannel: (channelId) => {
      focused();
      const snap = requireSnapshot();
      const channel = requireChannel(channelId);
      const locked = {
        ...channel,
        enterRestricted: true,
        permissions: { ...channel.permissions, enter: false },
      };
      snap.channels = snap.channels.map((c) => (c.id === channelId ? locked : c));
      emitServer("channelUpserted", { channel: locked });
    },
    updateChannel: (channelId, patch) => {
      focused();
      const snap = requireSnapshot();
      const updated = { ...requireChannel(channelId), ...patch };
      snap.channels = snap.channels.map((c) => (c.id === channelId ? updated : c));
      emitServer("channelUpserted", { channel: updated });
    },
    renameChannel: (channelId, name) => {
      focused();
      const snap = requireSnapshot();
      const renamed = { ...requireChannel(channelId), name };
      snap.channels = snap.channels.map((c) => (c.id === channelId ? renamed : c));
      emitServer("channelUpserted", { channel: renamed });
    },
    limitChannel: (channelId, maxUsers) => {
      focused();
      const snap = requireSnapshot();
      const limited = { ...requireChannel(channelId), maxUsers };
      snap.channels = snap.channels.map((c) => (c.id === channelId ? limited : c));
      emitServer("channelUpserted", { channel: limited });
    },
    addBareChannelPassword: (serverId, password) => {
      const token = { token: password, label: null, channels: [], lastUsedAt: null };
      channelTokens.set(serverId, [...(channelTokens.get(serverId) ?? []), token]);
    },
    focusServer: (serverId) => {
      focusedServerId = serverId;
    },
    setGamePluginManagedElsewhere: (id, managed) => {
      gamePlugins.setManagedElsewhere(id, managed);
      emit("gamePluginsChanged", {});
    },
    setSoundPackPick: (pick) => {
      soundPacks.setPackPick(pick);
    },
    setCustomSoundPick: (pick) => {
      soundPacks.setCustomPick(pick);
    },
    setGamePluginsNotice: (on) => {
      gamePlugins.setNotice(on);
    },
    setMumblePlugins: (plugins) => {
      mumblePlugins.set(plugins);
    },
    setMumblePluginsDisabledForRun: (disabled) => {
      mumblePlugins.setDisabledForRun(disabled);
      // The same switch stops Game plugins (FR-19.90).
      gamePlugins.setDisabledForRun(disabled);
    },
  };

  const api: MockApi = { ...guarded, kind: "mock", on, mock, mediaDemo };
  // The browser mock exposes itself for the measuring script and for the mock screenshots.
  if (typeof window !== "undefined") window.__mumcordMock = api;
  return api;
}

/** Pinned channel info (FR-1.48b): demo descriptions and the text behind a hash-only one. */
const noDescription = { description: null, hasDescription: false, maxUsers: null };

const MOCK_LOBBY_DESCRIPTION = "<p><b>Welcome to the Lobby!</b> Say hi and pick a channel.</p>";

const MOCK_FETCHED_DESCRIPTIONS = new Map<number, string>([
  [
    2,
    "<p><b>Raid rules</b></p><ul><li>Be on time: we start at 20:00 sharp.</li>" +
      "<li>Bring potions and food.</li><li>Push-to-talk during boss fights.</li>" +
      "<li>Loot is shared by need before greed.</li><li>Have fun and be kind.</li></ul>" +
      '<p>Guide: <a href="https://example.org/raid">example.org/raid</a></p>',
  ],
]);

const DEMO_DESCRIPTIONS = new Map<number, string>([
  [1, "<p>Hang out here and say hi. New? Check <b>#Gaming</b> for squads.</p>"],
  [
    2,
    "<p><b>Gaming</b>: find your squad below.</p><p>Push-to-talk in Squad channels, " +
      "and keep it friendly. Event nights are on Fridays at 20:00.</p>",
  ],
  [4, "<p>Ranked queue for <b>Squad A</b>. Strategy notes are pinned in #Gaming.</p>"],
]);
