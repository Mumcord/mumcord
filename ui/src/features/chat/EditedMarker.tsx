/**
 * The "(edited)" marker of an edited message (spec 21, section 5.3): quiet text in the timestamp
 * style whose tooltip tells when, or for an edit known only from someone else's history that the
 * original is shown until the author's Mumcord confirms it. It can be focused, so the tooltip is
 * reachable by keyboard and read out as the marker's description.
 */
import { useT } from "../../i18n/useT";
import { daysAgo } from "./grouping";

export interface EditedMarkerProps {
  /** ISO time of the last edit the reader has; `null` when only reported second-hand. */
  editedAt: string | null;
  /**
   * The author's name when the edit is known only from someone else's history (FR-21.19): the
   * reader still sees the original, and the tooltip says why.
   */
  reportedAuthor?: string;
  /** The reader wrote the message: they are told what people on Mumble see (OQ-21.5). */
  own: boolean;
  time: Intl.DateTimeFormat;
  fullTime: Intl.DateTimeFormat;
  tabIndex: number;
}

export function EditedMarker({
  editedAt,
  reportedAuthor,
  own,
  time,
  fullTime,
  tabIndex,
}: EditedMarkerProps) {
  const t = useT("chat");
  let tooltip: string;
  if (reportedAuthor !== undefined || editedAt === null) {
    tooltip = t("edit.reportedTooltip", { author: reportedAuthor ?? "" });
  } else {
    const when = new Date(editedAt);
    const ago = daysAgo(when, new Date());
    tooltip =
      ago === 0
        ? t("edit.editedToday", { time: time.format(when) })
        : ago === 1
          ? t("edit.editedYesterday", { time: time.format(when) })
          : t("edit.editedOn", { date: fullTime.format(when) });
  }
  return (
    <span
      className="chat-message__edited"
      // A roving stop like the other controls of a message: reachable once the message is active.
      tabIndex={tabIndex}
      data-tooltip={tooltip}
      data-tooltip-placement="right"
      data-tooltip-detail={own && reportedAuthor === undefined ? t("edit.mumbleNote") : undefined}
    >
      {t("edit.marker")}
    </span>
  );
}
