/**
 * The viewer's list (FR-25.4–FR-25.7): one row per person in a stable order, the full text
 * alternative of the map. Updates are never announced on their own (section 5.4).
 */
import { useTranslation } from "react-i18next";
import { Avatar } from "../members/Avatar";
import { rowDetail, rowDistance, rowLabel, type ViewerData } from "./viewerModel";

export function ViewerList({
  viewer,
  talking,
  headingId,
}: {
  viewer: ViewerData;
  talking: ReadonlySet<number>;
  headingId: string;
}) {
  const { t } = useTranslation("settings");
  const people = viewer.people;
  const inRange = people.filter((p) => p.inRange).length;
  const max = viewer.maxDistance;
  let empty: string | null = null;
  if (!viewer.connected) empty = t("positional.viewer.notConnected");
  else if (people.length === 0) empty = t("positional.viewer.nobody");
  return (
    <section className="pos-list" aria-labelledby={headingId}>
      <h3 id={headingId} className="pos-list__heading">
        {t("positional.viewer.nearby", { inRange, total: people.length })}
      </h3>
      {empty !== null ? (
        <p className="pos-list__empty">{empty}</p>
      ) : (
        <ul className="pos-list__rows">
          {people.map((person) => {
            const speaking = person.inRange && talking.has(person.session);
            return (
              <li
                key={person.session}
                className="pos-list__row"
                aria-label={rowLabel(t, person, speaking, max)}
                data-tooltip={person.name}
                data-talking={speaking || undefined}
                data-stale={(person.stale && !speaking) || undefined}
                data-out={!person.inRange || undefined}
              >
                <Avatar name={person.name} talking={speaking} size="sm" />
                <span className="pos-list__text" aria-hidden="true">
                  <span className="pos-list__name">{person.name}</span>
                  <span className="pos-list__detail">{rowDetail(t, person, speaking)}</span>
                </span>
                <span className="pos-list__distance" aria-hidden="true">
                  {rowDistance(t, person, max)}
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
