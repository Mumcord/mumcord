import { useTranslation } from "react-i18next";
import { WIZARD_EVENTS } from "../notifications/events";
import { EventHead, EventRows } from "../settings/sections/NotificationsSection";
import type { SettingsSectionProps } from "../settings/sections/types";
import { StepFrame } from "./StepFrame";

/**
 * "How should Mumcord tell you?" (Custom only, #660): how new messages and the activity on a
 * server notify, with the event rows of Settings → Notifications (#1115).
 */
export function NotificationsStep({
  settings,
  update,
  onNext,
}: SettingsSectionProps & { onNext: () => void }) {
  const { t } = useTranslation("wizard");
  const { t: ts } = useTranslation("settings");
  return (
    <StepFrame
      title={t("notifications.title")}
      subtitle={t("notifications.subtitle")}
      onSubmit={onNext}
    >
      <section
        className="wizard-card wizard-rows settings-group"
        aria-label={ts("notifications.title")}
      >
        <EventHead />
        <EventRows settings={settings} update={update} events={WIZARD_EVENTS} />
      </section>
      <p className="wizard-note">{ts("events.hint")}</p>
    </StepFrame>
  );
}
