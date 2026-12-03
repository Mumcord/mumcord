/**
 * The "(edited)" marker of an edited message (spec 21, section 5.3): quiet text in the timestamp
 * style whose tooltip tells when. It can be focused, so the tooltip is reachable by keyboard and
 * read out as the marker's description.
 */
import { useT } from "../../i18n/useT";
import { daysAgo } from "./grouping";

export interface EditedMarkerProps {
  /** ISO time of the last edit. */
  editedAt: string;
  /** The reader wrote the message: they are told what people on Mumble see (OQ-21.5). */
  own: boolean;
  time: Intl.DateTimeFormat;
  fullTime: Intl.DateTimeFormat;
  tabIndex: number;
}

export function EditedMarker({ editedAt, own, time, fullTime, tabIndex }: EditedMarkerProps) {
  const t = useT("chat");
  const when = new Date(editedAt);
  const ago = daysAgo(when, new Date());
  const tooltip =
    ago === 0
      ? t("edit.editedToday", { time: time.format(when) })
      : ago === 1
        ? t("edit.editedYesterday", { time: time.format(when) })
        : t("edit.editedOn", { date: fullTime.format(when) });
  return (
    <span
      className="chat-message__edited"
      // A roving stop like the other controls of a message: reachable once the message is active.
      tabIndex={tabIndex}
      data-tooltip={tooltip}
      data-tooltip-placement="right"
      data-tooltip-detail={own ? t("edit.mumbleNote") : undefined}
    >
      {t("edit.marker")}
    </span>
  );
}
