/**
 * Pure logic of the positional audio viewer (spec 25): texts of a list row and where a person
 * sits on the map. The backend already computed direction, distance and range; this only words
 * and draws them.
 */
import type { TFunction } from "i18next";
import type {
  PositionalHeight,
  PositionalPose,
  PositionalSector,
  PositionalViewer,
  ViewerOrientation,
} from "../../api";

/** A person of the viewer with plain numbers (the bindings allow `null` for floats). */
export interface ViewerPersonData {
  session: number;
  name: string;
  side: number;
  ahead: number;
  east: number;
  north: number;
  distance: number;
  sector: PositionalSector;
  height: PositionalHeight;
  inRange: boolean;
  secondsSinceHeard: number;
  stale: boolean;
}

export interface ViewerPoseData {
  position: number[];
  front: number[];
}

export interface ViewerOwnData {
  avatar: ViewerPoseData;
  camera: ViewerPoseData;
  context: string;
  identity: string;
}

/** What the viewer draws: the backend snapshot with plain numbers. */
export interface ViewerData {
  enabled: boolean;
  source: string | null;
  game: string | null;
  connected: boolean;
  minDistance: number;
  maxDistance: number;
  heading: number | null;
  own: ViewerOwnData | null;
  people: ViewerPersonData[];
}

const num = (value: number | null): number => value ?? 0;

const pose = (p: PositionalPose): ViewerPoseData => ({
  position: p.position.map(num),
  front: p.front.map(num),
});

/** The snapshot with every float a number; the engine never sends invalid ones. */
export function normalizeViewer(v: PositionalViewer): ViewerData {
  return {
    ...v,
    minDistance: num(v.minDistance),
    maxDistance: v.maxDistance ?? 1,
    own:
      v.own === null ? null : { ...v.own, avatar: pose(v.own.avatar), camera: pose(v.own.camera) },
    people: v.people.map((p) => ({
      ...p,
      side: num(p.side),
      ahead: num(p.ahead),
      east: num(p.east),
      north: num(p.north),
      distance: num(p.distance),
    })),
  };
}

/** "34 m", "< 1 m": whole metres in the user's locale (FR-25.8). */
export function distanceText(t: TFunction<"settings">, metres: number): string {
  if (metres < 1) return t("positional.viewer.underOneMetre");
  return t("positional.viewer.metres", { count: Math.round(metres) });
}

/** "ahead left", "ahead left, below" (FR-25.4). */
export function directionText(t: TFunction<"settings">, person: ViewerPersonData): string {
  const direction = t(`positional.viewer.direction.${person.sector}`);
  if (person.height === "level") return direction;
  return t(`positional.viewer.height.${person.height}`, { direction });
}

/** The second line of a list row (FR-25.4–FR-25.7). */
export function rowDetail(
  t: TFunction<"settings">,
  person: ViewerPersonData,
  talking: boolean,
): string {
  if (!person.inRange) return t("positional.viewer.outOfRange");
  const direction = directionText(t, person);
  if (talking) return t("positional.viewer.talking", { direction });
  if (person.stale) {
    return t("positional.viewer.stale", { direction, seconds: person.secondsSinceHeard });
  }
  return direction;
}

/** The distance column: "34 m", or "> 15 m" when out of range. */
export function rowDistance(
  t: TFunction<"settings">,
  person: ViewerPersonData,
  max: number,
): string {
  if (!person.inRange) return t("positional.viewer.beyond", { max: Math.round(max) });
  return distanceText(t, person.distance);
}

/** The row's accessible name: "Left, 3 metres, left" (section 5.3). */
export function rowLabel(
  t: TFunction<"settings">,
  person: ViewerPersonData,
  talking: boolean,
  max: number,
): string {
  if (!person.inRange) {
    return t("positional.viewer.a11y.outOfRange", { name: person.name, max: Math.round(max) });
  }
  const parts = [person.name];
  if (talking) parts.push(t("positional.viewer.a11y.talking"));
  parts.push(
    person.distance < 1
      ? t("positional.viewer.a11y.underOneMetre")
      : t("positional.viewer.a11y.metres", { count: Math.round(person.distance) }),
  );
  parts.push(directionText(t, person));
  if (person.stale) {
    parts.push(t("positional.viewer.a11y.stale", { count: person.secondsSinceHeard }));
  }
  return parts.join(", ");
}

/** A point on the map in units of the maximum distance: x to the right, y downwards. */
export interface MapPoint {
  x: number;
  y: number;
}

/**
 * Where a person sits on the map (FR-25.9): "Facing up" turns the map with the view (ahead is
 * up), "North up" keeps the game's axes (forward axis up). 1 is the maximum distance.
 */
export function mapPoint(
  person: ViewerPersonData,
  orientation: ViewerOrientation,
  max: number,
): MapPoint {
  const [right, up] =
    orientation === "facingUp" ? [person.side, person.ahead] : [person.east, person.north];
  return { x: right / max, y: -up / max };
}

/** Rotation of the view cone in degrees, clockwise from up. */
export function coneRotation(orientation: ViewerOrientation, heading: number | null): number {
  if (orientation === "facingUp" || heading === null) return 0;
  return (heading * 180) / Math.PI;
}

/** The three map rings in metres (FR-25.3): full volume, half the maximum, the maximum. */
export function rings(min: number, max: number): number[] {
  return [min, max / 2, max].filter((r, i, all) => r > 0 && all.indexOf(r) === i);
}

/** "x, y, z" in metres with one decimal, for "Details" (FR-25.10). */
export function vectorText(v: readonly number[], locale: string): string {
  const format = new Intl.NumberFormat(locale, {
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  });
  return v.map((c) => format.format(c)).join(", ");
}
