import { useTranslation } from "react-i18next";
import { openSettingsAt } from "../settings/settingsOpener";
import { useMumblePluginKeys } from "./useMumblePluginKeys";

const KEYBOARD = "M3 7h18v10H3zM7 10h.01M10 10h.01M13 10h.01M16 10h.01M8 14h8";

/**
 * Chip in the user panel's status strip, shown exactly while Mumble plugins receive the main
 * window's key presses (spec 19, FR-19.107). Names the plugins and opens their settings, where
 * each "Keyboard" switch can be turned off.
 */
export function MumblePluginKeysIndicator({ className }: { className: string }) {
  const { t } = useTranslation("userpanel");
  const names = useMumblePluginKeys();
  if (names.length === 0) return null;
  const label = t("mumblePluginKeys", { names: names.join(", ") });
  return (
    <button
      type="button"
      className={className}
      aria-label={label}
      data-tooltip={label}
      onClick={() => {
        openSettingsAt({ section: "plugins", group: "mumblePlugins.title" });
      }}
    >
      <svg
        className="userpanel-chip__icon"
        viewBox="0 0 24 24"
        aria-hidden="true"
        focusable="false"
      >
        <path
          d={KEYBOARD}
          fill="none"
          stroke="currentColor"
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
    </button>
  );
}
