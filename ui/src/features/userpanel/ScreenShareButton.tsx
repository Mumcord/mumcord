/**
 * Screen share button in the voice bar between headphones and camera (issue #1108). It starts and
 * stops the own share exactly like the Apps menu entry (FR-2.42, FR-2.65): the start dialog first,
 * then the system picker. Blocked, it stays focusable and its tooltip names the reason.
 */
import { useId } from "react";
import { useTranslation } from "react-i18next";
import { ShareStartDialog, shareBlockText, useOwnShare, useShareActions } from "../screenshare";

export function ScreenShareButton() {
  const { t } = useTranslation("screenshare");
  const { t: tP2p } = useTranslation("p2p");
  const share = useOwnShare();
  const actions = useShareActions(share);
  const reasonId = useId();
  const sharing = share.own !== null;
  const reason = sharing || share.block === null ? null : shareBlockText(t, tP2p, share.block);
  const label = sharing ? t("stop") : t("share");
  return (
    <span className="userpanel__split">
      <button
        type="button"
        className="userpanel__toggle userpanel__toggle--share"
        aria-pressed={sharing}
        aria-disabled={reason !== null || actions.starting || undefined}
        aria-label={label}
        aria-describedby={reason === null ? undefined : reasonId}
        data-tooltip={reason ?? (actions.starting ? t("choosing") : label)}
        onClick={() => {
          if (sharing) actions.stop();
          else void actions.start();
        }}
      >
        <span className="userpanel__icon">
          <svg
            viewBox="0 0 24 24"
            width="18"
            height="18"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
            focusable="false"
          >
            <rect x="2" y="3" width="20" height="14" rx="2" />
            <path d="M8 21h8M12 17v4" />
          </svg>
        </span>
      </button>
      {reason !== null && (
        <span id={reasonId} className="visually-hidden">
          {reason}
        </span>
      )}
      {actions.failed !== null && (
        <span className="visually-hidden" role="alert">
          {t(actions.failed)}
        </span>
      )}
      {actions.startDialog !== null && <ShareStartDialog {...actions.startDialog} />}
    </span>
  );
}
