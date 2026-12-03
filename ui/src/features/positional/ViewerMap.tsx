/**
 * The viewer's top-down map (FR-25.3, FR-25.5, FR-25.9): you in the centre with your view cone,
 * the three distance rings and everyone in range. Hidden from screen readers except for its
 * one-line summary; the list carries the same facts (section 5.4).
 */
import { useTranslation } from "react-i18next";
import type { ViewerOrientation } from "../../api";
import { avatarColorVar } from "../members/avatarColor";
import { coneRotation, distanceText, mapPoint, rings, type ViewerData } from "./viewerModel";

/** Radius of the maximum distance in SVG units. */
const RADIUS = 100;
/** Half the opening angle of the view cone, in degrees. */
const CONE_HALF_ANGLE = 30;
/** Longest name drawn on the map; longer ones are cut with "…" (full name in the tooltip). */
const MAP_NAME_LENGTH = 12;

function shortName(name: string): string {
  const chars = Array.from(name);
  return chars.length > MAP_NAME_LENGTH ? `${chars.slice(0, MAP_NAME_LENGTH - 1).join("")}…` : name;
}

function conePath(): string {
  const reach = RADIUS * 0.5;
  const a = (CONE_HALF_ANGLE * Math.PI) / 180;
  const x = reach * Math.sin(a);
  const y = -reach * Math.cos(a);
  return `M0 0L${String(-x)} ${String(y)}A${String(reach)} ${String(reach)} 0 0 1 ${String(x)} ${String(y)}Z`;
}

export function ViewerMap({
  viewer,
  orientation,
  talking,
}: {
  viewer: ViewerData;
  orientation: ViewerOrientation;
  talking: ReadonlySet<number>;
}) {
  const { t } = useTranslation("settings");
  const max = viewer.maxDistance;
  const shown = viewer.people.filter((p) => p.inRange);
  const rotation = coneRotation(orientation, viewer.heading);
  return (
    <div className="pos-map">
      <p className="visually-hidden">
        {t("positional.viewer.mapSummary", { count: shown.length })}
      </p>
      <svg
        className="pos-map__svg"
        viewBox="-120 -120 240 240"
        aria-hidden="true"
        focusable="false"
      >
        <line className="pos-map__axis" x1={-RADIUS - 8} y1={0} x2={RADIUS + 8} y2={0} />
        <line className="pos-map__axis" x1={0} y1={-RADIUS - 8} x2={0} y2={RADIUS + 8} />
        {rings(viewer.minDistance, max).map((r) => {
          const radius = (r / max) * RADIUS;
          return (
            <g key={r}>
              <circle className="pos-map__ring" data-outer={r === max || undefined} r={radius} />
              <text className="pos-map__ring-label" x={0} y={-radius + 9}>
                {distanceText(t, r)}
              </text>
            </g>
          );
        })}
        {orientation === "facingUp" && (
          <text className="pos-map__front" x={0} y={-RADIUS - 4}>
            {t("positional.viewer.front")}
          </text>
        )}
        <path
          className="pos-map__cone"
          d={conePath()}
          style={{ transform: `rotate(${String(rotation)}deg)` }}
        />
        {shown.map((person) => {
          const point = mapPoint(person, orientation, max);
          const x = point.x * RADIUS;
          const y = point.y * RADIUS;
          const speaking = talking.has(person.session);
          return (
            <g
              key={person.session}
              className="pos-map__person"
              data-stale={person.stale || undefined}
              data-talking={speaking || undefined}
            >
              <title>{person.name}</title>
              {speaking && <line className="pos-map__line" x1={0} y1={0} x2={x} y2={y} />}
              {speaking && <circle className="pos-map__talk-ring" cx={x} cy={y} r={12} />}
              <circle
                className="pos-map__avatar"
                cx={x}
                cy={y}
                r={8}
                style={{ fill: avatarColorVar(person.name) }}
              />
              <text className="pos-map__initial" x={x} y={y + 3}>
                {(person.name.trim()[0] ?? "?").toUpperCase()}
              </text>
              <text className="pos-map__name" x={x} y={y + 19}>
                {shortName(person.name)}
              </text>
              <text className="pos-map__distance" x={x} y={y + 27}>
                {distanceText(t, person.distance)}
              </text>
            </g>
          );
        })}
        <g className="pos-map__you">
          <circle r={8} />
          <path d="M0 -5L4 4L0 2L-4 4Z" style={{ transform: `rotate(${String(rotation)}deg)` }} />
          <text className="pos-map__name" x={0} y={19}>
            {t("positional.viewer.you")}
          </text>
        </g>
      </svg>
    </div>
  );
}
