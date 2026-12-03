import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { announce } from "../../a11y";
import "./remoteControl.css";

/** A small remote with a signal, so the marker never depends on its colour (FR-23.37). */
const REMOTE = "M8 10h8v11H8zM12 14v.01M12 17v.01M9 6.5a4.5 4.5 0 0 1 6 0M6.5 4a8 8 0 0 1 11 0";

/**
 * "Remote" beside the own name while a remote command holds push-to-talk (spec 23, 5.2). It is
 * only mounted for the hold, so it is announced once when it appears, not on every render.
 */
export function RemoteMarker() {
  const { t } = useTranslation("userpanel");
  const spoken = t("remoteMarker.spoken");

  useEffect(() => {
    announce(spoken);
  }, [spoken]);

  return (
    <span className="remote-marker" data-testid="remote-marker">
      <svg className="remote-marker__icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
        <path
          d={REMOTE}
          fill="none"
          stroke="currentColor"
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
      <span aria-hidden="true">{t("remoteMarker.label")}</span>
      <span className="visually-hidden">{spoken}</span>
    </span>
  );
}
