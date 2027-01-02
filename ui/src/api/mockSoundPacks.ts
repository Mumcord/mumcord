import type {
  CustomReport,
  CustomSoundView,
  NotifyEvent,
  PackInfo,
  PackPreview,
  PackReport,
  SoundTheme,
} from "../bindings/commands";
import { EngineError, type EngineCommands } from "./client";

/** The 29 sound names of a pack, in the engine's order (`SOUND_NAMES`). */
const ALL_SOUNDS = [
  "message",
  "mention",
  "user_joined",
  "user_left",
  "server_joined",
  "server_left",
  "voice_join",
  "channel_switch",
  "mute",
  "unmute",
  "deafen",
  "undeafen",
  "hang_up",
  "quit",
  "party_started",
  "party_joined",
  "party_left",
  "share_started",
  "share_stopped",
  "viewer_started",
  "viewer_stopped",
  "camera_started",
  "camera_stopped",
  "own_camera_started",
  "own_camera_stopped",
  "plugin_activity",
  "plugin_event",
  "kicked",
  "banned",
] as const;

/** What the next "Import sound pack" or "Replace sound" file picker answers. */
export type MockPackPick = "ok" | "invalid" | "cancel";
export type MockCustomPick = "ok" | "tooLong" | "cancel";

/** `?mockSoundPacks=invalid`: both pickers answer with a file that cannot be used (screenshots). */
export function soundPacksVariant(search: string): "default" | "invalid" {
  return new URLSearchParams(search).get("mockSoundPacks") === "invalid" ? "invalid" : "default";
}

/** The sound settings the pack commands change; the mock's settings record keeps them. */
export interface MockSoundSettings {
  soundPack: string | null;
  soundFallbackPack: string | null;
  soundTheme: SoundTheme;
  customSounds: CustomSoundView[];
}

function builtIn(id: string, name: string, sounds: readonly string[] = ALL_SOUNDS): PackInfo {
  return {
    id,
    manifest: { format: 1, name, author: "Mumcord", version: "1.0", description: null },
    builtIn: true,
    sounds: [...sounds],
    bytes: 412_000,
  };
}

/** The imported pack of the demo seed: 18 of the 29 sounds, as in the mockup. */
export const DEMO_PACK: PackInfo = {
  id: "lo-fi-desk",
  manifest: {
    format: 1,
    name: "Lo-fi Desk",
    author: "Mira",
    version: "2.0",
    description: "Warm, muted keys and soft clicks.",
  },
  builtIn: false,
  sounds: [
    "message",
    "mention",
    "user_joined",
    "server_joined",
    "voice_join",
    "channel_switch",
    "mute",
    "deafen",
    "hang_up",
    "party_started",
    "party_joined",
    "party_left",
    "share_started",
    "share_stopped",
    "viewer_started",
    "plugin_activity",
    "plugin_event",
    "kicked",
  ],
  bytes: 780_000,
};

export const DEMO_CUSTOM_SOUNDS: CustomSoundView[] = [
  { event: "channelJoins", fileName: "door-bell.ogg", trimDb: -4 },
  { event: "mention", fileName: "pling-soft.wav", trimDb: 0 },
];

const PENDING: PackPreview = {
  id: "night-owl",
  manifest: { format: 1, name: "Night Owl", author: "Alex", version: "1.2", description: null },
  sounds: [
    { name: "message", ms: 400, madeQuieter: false },
    { name: "user_joined", ms: 600, madeQuieter: false },
    { name: "user_left", ms: 550, madeQuieter: false },
    { name: "voice_join", ms: 900, madeQuieter: false },
    { name: "mute", ms: 200, madeQuieter: false },
    { name: "unmute", ms: 200, madeQuieter: false },
    { name: "deafen", ms: 300, madeQuieter: false },
    { name: "undeafen", ms: 300, madeQuieter: false },
    { name: "kicked", ms: 1100, madeQuieter: true },
  ],
  rejected: [
    { name: "channel_switch", problem: { kind: "tooLong", ms: 5200 } },
    { name: "mention", problem: { kind: "tooLarge", bytes: 1_450_000 } },
  ],
  skipped: ["fanfare.ogg"],
  missing: ALL_SOUNDS.filter(
    (name) =>
      ![
        "message",
        "user_joined",
        "user_left",
        "voice_join",
        "mute",
        "unmute",
        "deafen",
        "undeafen",
        "kicked",
        "channel_switch",
        "mention",
      ].includes(name),
  ),
  replaces: null,
};

function waveform(bars: number): number[] {
  return Array.from({ length: bars }, (_, i) =>
    Math.round(10 + 85 * Math.abs(Math.sin(i * 0.7)) * Math.exp(-i / bars)),
  );
}

const CUSTOM_OK: CustomReport = {
  fileName: "door-bell.ogg",
  kind: "oggOpus",
  bytes: 88_064,
  ms: 1800,
  waveform: waveform(72),
  problem: null,
};

const CUSTOM_TOO_LONG: CustomReport = {
  fileName: "long-chime.wav",
  kind: "wav",
  bytes: 403_200,
  ms: 4200,
  waveform: waveform(96),
  problem: { kind: "tooLong", ms: 4200 },
};

type SoundPackCommands = Pick<
  EngineCommands,
  | "soundPacksList"
  | "soundPackPick"
  | "soundPackPreviewPending"
  | "soundPackInstall"
  | "soundPackRemove"
  | "soundPackPreview"
  | "customSoundPick"
  | "customSoundPreview"
  | "customSoundSave"
  | "customSoundReset"
>;

/**
 * Sound packs and own sounds (#1113) for the mock: the bundled packs, the demo's imported
 * "Lo-fi Desk", and pickers that answer with a fixed file (valid by default).
 */
export function createMockSoundPacks({
  demo,
  invalid,
  sound,
  setSound,
}: {
  demo: boolean;
  invalid: boolean;
  sound: () => MockSoundSettings;
  setSound: (patch: Partial<MockSoundSettings>) => void;
}) {
  let packs: PackInfo[] = [
    builtIn("retro-arcade", "Retro Arcade"),
    builtIn("calm", "Calm"),
    builtIn("lo-fi", "Lo-fi"),
    builtIn("heeey", "Heeey", ["user_joined"]),
    ...(demo ? [DEMO_PACK] : []),
  ];
  let packPick: MockPackPick = invalid ? "invalid" : "ok";
  let customPick: MockCustomPick = invalid ? "tooLong" : "ok";
  let pending: PackPreview | null = null;
  let picked: CustomReport | null = null;

  const commands: SoundPackCommands = {
    soundPacksList: () => Promise.resolve(packs.map((pack) => ({ ...pack }))),
    soundPackPick: () => {
      if (packPick === "cancel") return Promise.resolve(null);
      if (packPick === "invalid") {
        pending = null;
        const report: PackReport = {
          status: "invalid",
          file_name: "my-sounds.zip",
          problems: [{ kind: "manifestMissing" }, { kind: "unsupported", file: "alarm.aiff" }],
        };
        return Promise.resolve(report);
      }
      const installed = packs.find((pack) => pack.id === PENDING.id);
      pending = { ...PENDING, replaces: installed ? installed.manifest.version : null };
      const report: PackReport = {
        status: "ok",
        file_name: "night-owl-1.2.mcsounds",
        preview: pending,
      };
      return Promise.resolve(report);
    },
    soundPackPreviewPending: () => Promise.resolve(null),
    soundPackInstall: () => {
      if (pending === null) {
        return Promise.reject(new EngineError("invalidInput", "no pack was picked"));
      }
      const installed: PackInfo = {
        id: pending.id,
        manifest: pending.manifest,
        builtIn: false,
        sounds: pending.sounds.map((entry) => entry.name),
        bytes: 220_000,
      };
      packs = [...packs.filter((pack) => pack.id !== installed.id), installed];
      pending = null;
      setSound({
        soundPack: installed.id,
        ...(sound().soundFallbackPack === installed.id ? { soundFallbackPack: null } : {}),
      });
      return Promise.resolve(installed.id);
    },
    soundPackRemove: (id) => {
      const pack = packs.find((entry) => entry.id === id);
      if (pack === undefined || pack.builtIn) {
        return Promise.reject(new EngineError("invalidInput", "this pack cannot be removed"));
      }
      packs = packs.filter((entry) => entry.id !== id);
      if (sound().soundFallbackPack === id) setSound({ soundFallbackPack: null });
      if (sound().soundPack === id) {
        setSound({ soundPack: sound().soundFallbackPack, soundFallbackPack: null });
      }
      return Promise.resolve(null);
    },
    soundPackPreview: () => Promise.resolve(null),
    customSoundPick: () => {
      picked =
        customPick === "cancel" ? null : customPick === "tooLong" ? CUSTOM_TOO_LONG : CUSTOM_OK;
      return Promise.resolve(picked && { ...picked });
    },
    customSoundPreview: () => Promise.resolve(null),
    customSoundSave: (event: NotifyEvent, trimDb: number) => {
      if (picked === null || picked.problem !== null) {
        return Promise.reject(new EngineError("invalidInput", "no usable file was picked"));
      }
      const own = { event, fileName: picked.fileName, trimDb };
      setSound({
        customSounds: [...sound().customSounds.filter((entry) => entry.event !== event), own],
      });
      return Promise.resolve(null);
    },
    customSoundReset: (events: NotifyEvent[]) => {
      setSound({
        customSounds: sound().customSounds.filter((entry) => !events.includes(entry.event)),
      });
      return Promise.resolve(null);
    },
  };

  return {
    commands,
    setPackPick: (next: MockPackPick) => {
      packPick = next;
    },
    setCustomPick: (next: MockCustomPick) => {
      customPick = next;
    },
  };
}
