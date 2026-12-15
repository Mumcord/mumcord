/**
 * Third-party Mumble plugins of the mock engine (spec 19): a small in-memory list, so the
 * "Mumble plugins" group of the settings and its dialogs can be tried, tested and photographed
 * without a helper process. Nothing is read from disk; "Install from file…" finds a fictional
 * bundle.
 *
 * `?mockMumblePlugins=<variant>` in the address turns the global switch on and picks the list:
 * `plugins` (also without a value: one running plugin, one stopped after a crash), `empty`,
 * `states` (one plugin in every state) and `noRun` (started with `--no-mumble-plugins`).
 */
import type {
  MumblePlugin,
  MumblePluginAbilityList,
  MumblePluginFailure,
  MumblePluginInstallCandidate,
  MumblePluginPermissionKind,
  MumblePluginPermissionSet,
  MumblePluginSandboxInfo,
  MumblePluginsOverview,
  MumblePluginStatus,
} from "../bindings/commands";
import { EngineError } from "./client";

export type MockMumblePluginsVariant = "plugins" | "empty" | "states" | "noRun";

const VARIANTS: readonly MockMumblePluginsVariant[] = ["plugins", "empty", "states", "noRun"];

/** The variant the address asks for; `null` without the parameter. */
export function mumblePluginsVariant(search: string): MockMumblePluginsVariant | null {
  const value = new URLSearchParams(search).get("mockMumblePlugins");
  if (value === null) return null;
  return VARIANTS.find((variant) => variant === value) ?? "plugins";
}

const NO_ABILITIES: MumblePluginAbilityList = {
  audio: false,
  keyboard: false,
  positional: false,
  pluginMessages: false,
  selfReportedUpdates: false,
};

/** A fictional SHA-256 fingerprint: 64 lower-case hex digits that differ per `seed`. */
function fingerprint(seed: number): string {
  let value = (seed + 1) * 0x9e3779b1;
  let hex = "";
  while (hex.length < 64) {
    value = Math.imul(value ^ (value >>> 15), 0x85ebca6b) >>> 0;
    hex += value.toString(16).padStart(8, "0");
  }
  return hex.slice(0, 64);
}

const NO_PERMISSIONS: MumblePluginPermissionSet = {
  act: false,
  messages: false,
  keyboard: false,
  positional: false,
  audio: false,
};

function plugin(
  id: string,
  name: string,
  version: string,
  status: MumblePluginStatus,
  more: Partial<MumblePlugin> = {},
): MumblePlugin {
  return {
    id,
    reportedName: name,
    bundleName: null,
    reportedVersion: version,
    bundleVersion: null,
    author: "Example Author",
    description: null,
    apiVersion: "1.2.0",
    fileName: `lib${id}.so`,
    size: 48_128,
    sha256: fingerprint(id.length * 31 + id.charCodeAt(0)),
    abilities: { ...NO_ABILITIES },
    status,
    enabled: status === "running" || status === "starting",
    permissions: { ...NO_PERMISSIONS },
    audioConfirmed: false,
    audioTooSlow: false,
    deliveringPositions: false,
    updateUrl: null,
    sandbox: false,
    sandboxLimits: sandboxLimits(more.permissions?.positional ?? false),
    ...more,
  };
}

/** What the mock's sandbox blocks: like Linux with Landlock. */
function sandboxLimits(positional: boolean): MumblePluginSandboxInfo {
  return positional
    ? { files: "changesBlocked", network: true, programs: true, reason: "gameMemory" }
    : { files: "blocked", network: true, programs: true, reason: null };
}

const AFK_MOVER = plugin("afkmover", "AFK mover", "1.2.0", "running", {
  author: "Mika Lindqvist",
  description: "Moves people who have been silent for a while into the AFK channel.",
  size: 96_256,
  abilities: { ...NO_ABILITIES, pluginMessages: true, selfReportedUpdates: true },
  permissions: { ...NO_PERMISSIONS, act: true, messages: true },
  updateUrl: "https://example.org/afk-mover/releases/1.3.0/afkmover.mumble_plugin",
});

const RADIO_SIM = plugin("radiosim", "Radio sim", "0.9.1", "stoppedAfterCrash", {
  author: "Open Radio Project",
  description: "Makes voices sound like a hand-held radio, with squelch and range.",
  bundleName: "Radio sim",
  bundleVersion: "0.9.1",
  size: 412_672,
  abilities: { ...NO_ABILITIES, audio: true, keyboard: true, positional: true },
  permissions: { ...NO_PERMISSIONS, positional: true },
});

function seed(variant: MockMumblePluginsVariant): MumblePlugin[] {
  if (variant === "empty") return [];
  if (variant !== "states") return [{ ...AFK_MOVER }, { ...RADIO_SIM }];
  return [
    // Its sandbox is on (#981).
    { ...AFK_MOVER, sandbox: true },
    plugin("chatlog", "Chat logger", "2.0.3", "off", {
      description: "Writes a text file per channel.",
    }),
    plugin("linkbridge", "Link bridge", "0.4.0", "starting"),
    plugin("mapradar", "Map radar", "1.1.0", "running", {
      abilities: { ...NO_ABILITIES, positional: true },
      permissions: { ...NO_PERMISSIONS, positional: true },
      deliveringPositions: true,
    }),
    plugin("oldtimer", "Old timer", "0.1.0", "incompatible", { apiVersion: "2.0.0" }),
    plugin("overlayx", "Overlay X", "3.1.0", "cannotLoad", {
      // Never started: nothing reported yet, the bundle's texts stand in.
      reportedName: null,
      reportedVersion: null,
      author: null,
      apiVersion: null,
      bundleName: "Overlay X",
      bundleVersion: "3.1.0",
    }),
    // It crashed with its sandbox on: the row says the sandbox may be the cause (#981).
    { ...RADIO_SIM, sandbox: true },
    plugin("soundboard", "Soundboard", "1.0.0", "notResponding", {
      abilities: { ...NO_ABILITIES, audio: true, keyboard: true },
    }),
    // Mumcord turned its audio access off: it was too slow (FR-19.51b).
    plugin("voicefx", "Voice FX", "2.2.0", "running", {
      abilities: { ...NO_ABILITIES, audio: true },
      audioConfirmed: true,
      audioTooSlow: true,
    }),
    plugin("teamtags", "Team tags", "1.4.2", "changed", { enabled: true, abilities: null }),
  ];
}

/** What turning a plugin on leads to in the mock, by the state it was seeded with. */
function startOutcome(status: MumblePluginStatus): MumblePluginStatus {
  return status === "incompatible" || status === "cannotLoad" || status === "changed"
    ? status
    : "running";
}

function fail(reason: MumblePluginFailure): never {
  throw new EngineError("mumblePlugin", reason);
}

const ACCEPTED_FILE = /\.(mumble_plugin|so|dll|dylib)$/i;

export interface MockMumblePlugins {
  list(): MumblePluginsOverview;
  pick(): MumblePluginInstallCandidate;
  inspect(path: string): MumblePluginInstallCandidate;
  approveChanged(id: string): MumblePluginInstallCandidate;
  install(token: string, keepSettings: boolean): string;
  setPermission(id: string, permission: MumblePluginPermissionKind, on: boolean): void;
  setSandbox(id: string, on: boolean): void;
  cancel(token: string): void;
  remove(id: string): void;
  setEnabled(id: string, enabled: boolean): void;
  /** The global switch was turned (`settingsUpdate`). */
  allowedChanged(): void;
  /** Replaces the installed plugins, e.g. to show a crash in a test. */
  set(plugins: readonly MumblePlugin[]): void;
  /** Pretends this run was started with `--no-mumble-plugins`. */
  setDisabledForRun(disabled: boolean): void;
}

export function createMockMumblePlugins(options: {
  variant: MockMumblePluginsVariant | null;
  allowed: () => boolean;
  changed: () => void;
}): MockMumblePlugins {
  let plugins = seed(options.variant ?? "plugins");
  let disabledForRun = options.variant === "noRun";
  // How each plugin starts when it is switched on, remembered from its first state.
  const outcomes = new Map<string, MumblePluginStatus>(
    plugins.map((p) => [p.id, startOutcome(p.status)]),
  );
  const pending = new Map<string, MumblePluginInstallCandidate>();
  let tokens = 0;

  const stopped = (): boolean => disabledForRun || !options.allowed();

  function gate(): void {
    if (disabledForRun) fail("disabledForRun");
    if (!options.allowed()) fail("notAllowed");
  }

  function find(id: string): MumblePlugin {
    return plugins.find((p) => p.id === id) ?? fail("unknownPlugin");
  }

  function offer(candidate: Omit<MumblePluginInstallCandidate, "token" | "replaces">) {
    const installed = plugins.find((p) => p.id === candidate.id);
    tokens += 1;
    const offered: MumblePluginInstallCandidate = {
      ...candidate,
      token: `mock-candidate-${String(tokens)}`,
      replaces: installed
        ? {
            version: installed.reportedVersion ?? installed.bundleVersion,
            sha256: installed.sha256,
          }
        : null,
    };
    pending.set(offered.token, offered);
    return { ...offered };
  }

  return {
    list: () => ({
      allowed: options.allowed(),
      disabledForRun,
      // While Mumble plugins are stopped nothing runs; the switches keep their positions.
      plugins: plugins.map((p) =>
        stopped() && (p.status === "running" || p.status === "starting")
          ? { ...p, status: "off" }
          : { ...p },
      ),
    }),
    pick: () => {
      gate();
      return offer({
        id: "squadradio",
        displayName: "Squad Radio",
        fileName: "squad-radio.mumble_plugin",
        bundleVersion: "2.1.0",
        size: 187_392,
        sha256: fingerprint(4711 + tokens),
        abilities: { ...NO_ABILITIES, keyboard: true, positional: true, pluginMessages: true },
      });
    },
    inspect: (path) => {
      gate();
      const fileName = path.split(/[\\/]/).pop() ?? path;
      if (!ACCEPTED_FILE.test(fileName)) fail("unsupportedFile");
      const bundle = fileName.toLowerCase().endsWith(".mumble_plugin");
      const base = fileName.replace(ACCEPTED_FILE, "");
      const id = base.replace(/^lib/, "").toLowerCase();
      if (!/^[a-z0-9][a-z0-9_.-]*$/.test(id)) fail("invalidId");
      return offer({
        id,
        displayName: bundle ? base : fileName,
        fileName,
        bundleVersion: bundle ? "1.0.0" : null,
        size: 64_512,
        sha256: fingerprint(fileName.length * 131 + tokens),
        abilities: { ...NO_ABILITIES, pluginMessages: true },
      });
    },
    approveChanged: (id) => {
      gate();
      const installed = find(id);
      return offer({
        id,
        displayName: installed.bundleName ?? installed.fileName,
        fileName: installed.fileName,
        bundleVersion: installed.bundleVersion,
        size: installed.size + 1_024,
        sha256: fingerprint(9000 + tokens),
        abilities: installed.abilities ?? { ...NO_ABILITIES, keyboard: true },
      });
    },
    install: (token, keepSettings) => {
      gate();
      const candidate = pending.get(token) ?? fail("unknownToken");
      pending.delete(token);
      const previous = plugins.find((p) => p.id === candidate.id);
      // FR-19.56: switches stay only if the user said so, and never for a new ability.
      const kept = previous !== undefined && keepSettings ? previous.permissions : NO_PERMISSIONS;
      const had = (ability: "pluginMessages" | "keyboard" | "positional" | "audio") =>
        previous?.abilities?.[ability] === true && candidate.abilities[ability];
      const installed: MumblePlugin = {
        id: candidate.id,
        // A plugin reports its texts when it first runs.
        reportedName: null,
        bundleName: candidate.bundleVersion === null ? null : candidate.displayName,
        reportedVersion: null,
        bundleVersion: candidate.bundleVersion,
        author: null,
        description: null,
        apiVersion: null,
        fileName: candidate.fileName,
        size: candidate.size,
        sha256: candidate.sha256,
        abilities: { ...candidate.abilities },
        status: "off",
        enabled: false,
        permissions: {
          act: kept.act,
          messages: kept.messages && had("pluginMessages"),
          keyboard: kept.keyboard && had("keyboard"),
          positional: kept.positional && had("positional"),
          audio: kept.audio && had("audio"),
        },
        audioConfirmed: previous?.audioConfirmed ?? false,
        audioTooSlow: false,
        deliveringPositions: false,
        updateUrl: null,
        // A new file of the plugin keeps the sandbox choice (#981).
        sandbox: previous?.sandbox ?? false,
        sandboxLimits: sandboxLimits(kept.positional && had("positional")),
      };
      plugins = [...plugins.filter((p) => p.id !== candidate.id), installed].sort((a, b) =>
        a.id.localeCompare(b.id),
      );
      outcomes.set(candidate.id, "running");
      options.changed();
      return candidate.id;
    },
    cancel: (token) => {
      pending.delete(token);
    },
    remove: (id) => {
      find(id);
      plugins = plugins.filter((p) => p.id !== id);
      outcomes.delete(id);
      options.changed();
    },
    setEnabled: (id, enabled) => {
      if (enabled) gate();
      const current = find(id);
      const status = enabled ? (outcomes.get(id) ?? "running") : "off";
      const started: Partial<MumblePlugin> =
        status === "running" && current.reportedName === null
          ? {
              reportedName: current.bundleName ?? current.id,
              reportedVersion: current.bundleVersion ?? "1.0.0",
              author: "Example Author",
              apiVersion: "1.2.0",
            }
          : {};
      plugins = plugins.map((p) => (p.id === id ? { ...p, ...started, status, enabled } : p));
      options.changed();
    },
    setPermission: (id, permission, on) => {
      find(id);
      // "Audio access" on records its confirmation and clears a "too slow" note.
      const audioOn = permission === "audio" && on;
      plugins = plugins.map((p) =>
        p.id === id
          ? {
              ...p,
              permissions: { ...p.permissions, [permission]: on },
              audioConfirmed: p.audioConfirmed || audioOn,
              audioTooSlow: p.audioTooSlow && !audioOn,
              sandboxLimits: permission === "positional" ? sandboxLimits(on) : p.sandboxLimits,
            }
          : p,
      );
      options.changed();
    },
    setSandbox: (id, on) => {
      find(id);
      plugins = plugins.map((p) => (p.id === id ? { ...p, sandbox: on } : p));
      options.changed();
    },
    allowedChanged: () => {
      options.changed();
    },
    set: (next) => {
      plugins = next.map((p) => ({ ...p }));
      for (const p of plugins) outcomes.set(p.id, startOutcome(p.status));
      options.changed();
    },
    setDisabledForRun: (disabled) => {
      disabledForRun = disabled;
      options.changed();
    },
  };
}
