import { useId } from "react";
import { useTranslation } from "react-i18next";
import { openInBrowser } from "../../chat/openLink";

export const GOOGLE_PLAY_URL = "https://play.google.com/store/apps/details?id=app.mumcord.mobile";
/**
 * The App Store release is still in review, so "App Store" opens the TestFlight invitation
 * (spec 05, FR-5.68). Once the app is published this becomes
 * https://apps.apple.com/app/id6843644636.
 */
export const APP_STORE_URL = "https://testflight.apple.com/join/nXS15tyr";

/** Store names are brands and stay untranslated. */
const STORES = [
  { name: "Google Play", url: GOOGLE_PLAY_URL },
  { name: "App Store", url: APP_STORE_URL },
] as const;

/**
 * Where to get the phone app (spec 05, FR-5.68): a lead text and one link per store. The links
 * are real links for keyboard and screen reader; a click opens the system browser.
 */
export function PhoneAppLinks({ lead, centered = false }: { lead: string; centered?: boolean }) {
  const { t } = useTranslation("settings");
  const leadId = useId();
  return (
    <div
      className={centered ? "phone-apps phone-apps--centered" : "phone-apps"}
      role="group"
      aria-labelledby={leadId}
    >
      <span id={leadId} className="settings-hint">
        {lead}
      </span>
      <span className="phone-apps__links">
        {STORES.map((store) => (
          <a
            key={store.name}
            className="settings-button phone-apps__link"
            href={store.url}
            aria-label={t("phoneApp.storeLink", { store: store.name })}
            onClick={(event) => {
              event.preventDefault();
              openInBrowser(store.url);
            }}
          >
            {store.name} <span aria-hidden="true">↗</span>
          </a>
        ))}
      </span>
    </div>
  );
}
