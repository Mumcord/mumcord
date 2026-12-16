/**
 * The channel header while the watch party's cinema view is open (issue #163): a "Watch together · n"
 * pill next to the channel name, and "Mini player" (back to the chat, the party goes on in the mini
 * bar) and "Leave party" with the other header actions. The header itself stays the channel's.
 * In a narrow header the three keep only their icons (and the pill its count); the labels stay
 * for screen readers and move into the tooltips (issue #1104).
 */
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useHeaderNarrow } from "../chat/useHeaderNarrow";
import { MediaIcon } from "../media/icons";
import { leaveCinema, useMediaView } from "../media/mediaView";
import { leaveWatchParty } from "./startParty";
import { useWatchParty } from "./watchPartyStore";
import "./watchParty.css";

/**
 * Below this chat header width the party pill and buttons drop their labels, before "Listen in"
 * does (32rem). With the German labels, the longest, the full party header leaves the channel
 * name about 10rem here.
 */
const COMPACT_PARTY_REM = 64;

function useCinemaParty(serverId: number) {
  const view = useMediaView();
  const live = useWatchParty(serverId);
  return view.cinema === "watch" && live !== null && live.party.joined ? live.party : null;
}

/** The channel title with the party pill beside it; just the title while the cinema is closed. */
export function WatchHeaderTitle({
  serverId,
  children,
}: {
  serverId: number;
  children: ReactNode;
}): ReactNode {
  const { t } = useTranslation("watchparty");
  const party = useCinemaParty(serverId);
  const { ref, narrow } = useHeaderNarrow(COMPACT_PARTY_REM);
  if (party === null) return children;
  const count = party.participants.length;
  const label = t("headerPill", { count });
  return (
    <div ref={ref} className="watch-header">
      {children}
      <span
        className="watch-header__pill"
        data-compact={narrow}
        data-tooltip={narrow ? label : undefined}
      >
        <MediaIcon name="play" size={10} />
        {narrow ? (
          <>
            <span className="visually-hidden">{label}</span>
            <span aria-hidden="true">{count}</span>
          </>
        ) : (
          label
        )}
      </span>
    </div>
  );
}

export function WatchHeaderActions({ serverId }: { serverId: number }): ReactNode {
  const { t } = useTranslation("watchparty");
  const party = useCinemaParty(serverId);
  const { ref, narrow } = useHeaderNarrow(COMPACT_PARTY_REM);
  if (party === null) return null;
  const labelClass = narrow ? "visually-hidden" : undefined;
  return (
    <>
      <button
        ref={ref}
        type="button"
        className="button watch-header__action"
        data-compact={narrow}
        data-tooltip={narrow ? t("miniPlayer") : undefined}
        onClick={leaveCinema}
      >
        <MediaIcon name="mini" size={14} />
        <span className={labelClass}>{t("miniPlayer")}</span>
      </button>
      <button
        type="button"
        className="button watch-header__action watch-header__action--leave"
        data-compact={narrow}
        data-tooltip={narrow ? t("leave") : undefined}
        onClick={() => {
          leaveWatchParty(serverId, t("leaveFailed"));
        }}
      >
        <MediaIcon name="leave" size={14} />
        <span className={labelClass}>{t("leave")}</span>
      </button>
    </>
  );
}
