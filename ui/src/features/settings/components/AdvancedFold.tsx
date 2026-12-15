import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";

/**
 * "Advanced" at the end of a settings page (#1117): one collapsed row naming what it holds,
 * opening a grid of rarely used cards. A native `<details>`, so it is keyboard operable and
 * announced as expanded or collapsed. The cards stay mounted while it is closed, so a search pick
 * can find a control inside and open the fold (see `revealFolds`).
 */
export function AdvancedFold({ summary, children }: { summary: string; children: ReactNode }) {
  const { t } = useTranslation("settings");
  return (
    <details className="settings-fold">
      <summary className="settings-fold__summary">
        <svg
          className="settings-fold__chevron"
          viewBox="0 0 24 24"
          width="16"
          height="16"
          aria-hidden="true"
          focusable="false"
        >
          <path
            d="M9 6l6 6l-6 6"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
        <span className="settings-fold__title">{t("advancedFold.title")}</span>
        <span className="settings-fold__hint">{summary}</span>
      </summary>
      <div className="settings-page__cards settings-fold__cards">{children}</div>
    </details>
  );
}
