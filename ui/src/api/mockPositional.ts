/**
 * Positional audio of the mock engine (spec 25): without a parameter no game delivers positions.
 * `?mockPositional` in the address turns positional audio on with a fictional game and the people
 * of the issue #868 mockup around you, one of them talking, for trying and photographing the
 * viewer; `?mockPositional=noGame` turns it on without a game (the empty state).
 */
import type {
  PositionalSettings,
  PositionalStatus,
  PositionalViewer,
  PositionalPerson,
  PositionalSector,
} from "../bindings/commands";

export type MockPositionalVariant = "scene" | "noGame";

/** The variant the address asks for; `null` without the parameter. */
export function positionalVariant(search: string): MockPositionalVariant | null {
  const value = new URLSearchParams(search).get("mockPositional");
  if (value === null) return null;
  return value === "noGame" ? "noGame" : "scene";
}

/** The mockup's distances: full volume to 5 m, silent beyond 50 m. */
export const MOCK_POSITIONAL_SETTINGS: PositionalSettings = {
  enabled: true,
  minDistance: 5,
  maxDistance: 50,
  viewerOrientation: "facingUp",
};

const SECTORS: readonly PositionalSector[] = [
  "ahead",
  "aheadRight",
  "right",
  "behindRight",
  "behind",
  "behindLeft",
  "left",
  "aheadLeft",
];

/** Session of the person who talks while the viewer is open. */
export const MOCK_TALKING_SESSION = 902;

/** name, session, clockwise angle from ahead in degrees, distance in metres. */
const SCENE: readonly [string, number, number, number][] = [
  ["Mira", 901, 35, 38],
  ["Jonas", MOCK_TALKING_SESSION, 120, 34],
  ["Ayla", 903, 235, 34],
  ["Dex", 904, 325, 31],
  ["Tomo", 905, 0, 45],
  ["Kiri", 906, 200, 64],
];

function person(
  [name, session, angle, distance]: (typeof SCENE)[number],
  max: number,
): PositionalPerson {
  const radians = (angle * Math.PI) / 180;
  const side = Math.sin(radians) * distance;
  const ahead = Math.cos(radians) * distance;
  return {
    session,
    name,
    side,
    ahead,
    // The fictional camera looks along the game's forward axis.
    east: side,
    north: ahead,
    distance,
    sector: SECTORS[Math.round(angle / 45) % 8] ?? "ahead",
    height: "level",
    inRange: distance <= max,
    secondsSinceHeard: name === "Ayla" ? 12 : 0,
    stale: name === "Ayla",
  };
}

export function createMockPositional({
  variant,
  settings,
  talk,
}: {
  variant: MockPositionalVariant | null;
  settings: () => PositionalSettings;
  /** Marks a person as talking on the voice server. */
  talk: (session: number) => void;
}) {
  const game = () => variant === "scene" && settings().enabled;
  const status = (): PositionalStatus => ({
    enabled: settings().enabled,
    source: game() ? "Mumble Link" : null,
    game: game() ? "Rocket Arena" : null,
    senders: game() ? SCENE.map(([, session]) => session) : [],
  });
  const viewer = (): PositionalViewer => {
    const { enabled, minDistance, maxDistance } = settings();
    const people = game() ? SCENE.map((p) => person(p, maxDistance ?? 15)) : [];
    return {
      enabled,
      source: status().source,
      game: status().game,
      connected: true,
      minDistance,
      maxDistance,
      heading: game() ? 0 : null,
      own: game()
        ? {
            avatar: { position: [12.4, 1.8, -30.2], front: [0, 0, 1] },
            camera: { position: [12.4, 3.1, -33.0], front: [0, -0.2, 0.98] },
            context: "Rocket Arena match-4711",
            identity: '{"team":"blue"}',
          }
        : null,
      people: [
        ...people.filter((p) => p.inRange).sort((a, b) => a.name.localeCompare(b.name)),
        ...people.filter((p) => !p.inRange),
      ],
    };
  };
  return {
    status,
    open: (): PositionalViewer => {
      if (game()) talk(MOCK_TALKING_SESSION);
      return viewer();
    },
    viewer,
  };
}
