import { useTranslation } from "react-i18next";
import { openInBrowser } from "../../chat/openLink";

/**
 * "Release notes": opens the release page the backend built (FR-18.22) in the browser, through
 * the guarded external-link path. Its accessible name says what opens and where.
 */
export function ReleaseNotesLink(props: { product: string; latest: string; url: string }) {
  const { t } = useTranslation("p2p");
  return (
    <button
      type="button"
      className="cmp-link"
      aria-label={t("companion.releaseNotesLabel", {
        product: props.product,
        latest: props.latest,
      })}
      onClick={() => {
        openInBrowser(props.url);
      }}
    >
      {t("companion.releaseNotes")}
      <span aria-hidden="true"> ↗</span>
    </button>
  );
}
