import { useId } from "react";
import { useTranslation } from "react-i18next";
import { CompanionIcon } from "./CompanionIcon";
import { noticeTitle, type NoticeCompanion } from "./notice";
import { COMPANION_PRODUCT } from "./products";
import { ReleaseNotesLink } from "./ReleaseNotesLink";
import "./companion.css";

/** Longer server names are cut in the visible title; assistive technology gets the full one. */
const MAX_NAME_LENGTH = 40;

/**
 * The quiet notice for an admin of a server with outdated companions (spec 18, section 5.2).
 * It never takes focus and has one action besides the links: "Dismiss".
 */
export function CompanionNoticeView(props: {
  /** The server's name from the user's own server list; plain text. */
  serverName: string;
  companions: readonly NoticeCompanion[];
  onDismiss: () => void;
}) {
  const { t } = useTranslation("appwindow");
  const titleId = useId();
  const { serverName, companions } = props;
  const shortName =
    serverName.length > MAX_NAME_LENGTH
      ? `${serverName.slice(0, MAX_NAME_LENGTH - 1)}…`
      : serverName;
  const fullTitle = noticeTitle(t, companions, serverName);
  const security = companions.some(({ update }) => update.security);
  return (
    <section className="cmp-notice" aria-labelledby={titleId}>
      <CompanionIcon kind={security ? "warning" : "info"} />
      <div className="cmp-notice__body">
        <h2 id={titleId} className="cmp-notice__title" aria-label={fullTitle}>
          {noticeTitle(t, companions, shortName)}
        </h2>
        <ul className="cmp-notice__list">
          {companions.map(({ update, running, latest, url }) => (
            <li key={update.companion}>
              <p className="cmp-notice__line">
                {t(update.security ? "companionNotice.lineSecurity" : "companionNotice.line", {
                  product: COMPANION_PRODUCT[update.companion],
                  running,
                  latest,
                })}
              </p>
              <ReleaseNotesLink
                product={COMPANION_PRODUCT[update.companion]}
                latest={latest}
                url={url}
              />
            </li>
          ))}
        </ul>
        <p className="cmp-notice__reason">{t("companionNotice.reason")}</p>
        <div className="cmp-notice__actions">
          <button type="button" className="button" onClick={props.onDismiss}>
            {t("companionNotice.dismiss")}
          </button>
        </div>
      </div>
    </section>
  );
}
