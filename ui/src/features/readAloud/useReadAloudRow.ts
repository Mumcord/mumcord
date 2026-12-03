import { useTranslation } from "react-i18next";
import type { Settings } from "../../api";
import { useAppInfo } from "../settings/useAppInfo";
import { blocksSwitch, unavailableKey } from "./availability";
import { useReadAloudStatus } from "./readAloudStore";
import { useReadAloudCheck } from "./useReadAloudCheck";

export interface ReadAloudRow {
  /** Text of the row's "?" tip. */
  tip: string;
  /** Why read aloud is on but silent, or cannot be used; shown under the label (FR-22.50). */
  status: string | undefined;
  /** No speech service or voice: the switch is disabled (FR-22.47). */
  blocked: boolean;
}

/**
 * The "Read aloud" row of the quick settings (spec 22 section 5.2). While read aloud is on,
 * opening the popover checks availability again (FR-22.48); while it is off, the system's
 * speech service is not contacted (FR-22.1).
 */
export function useReadAloudRow(settings: Settings | null): ReadAloudRow {
  const { t } = useTranslation("userpanel");
  const { t: tSettings } = useTranslation("settings");
  const enabled = settings?.readAloud.enabled === true;
  useReadAloudCheck(enabled);
  const { availability, silenced } = useReadAloudStatus();
  const info = useAppInfo();
  const reason = unavailableKey(availability, info?.os);
  let status: string | undefined;
  if (reason !== null) status = tSettings(reason);
  else if (enabled && silenced === "doNotDisturb") status = t("quickSettings.readAloudDnd");
  else if (enabled && silenced === "deafened") status = t("quickSettings.readAloudDeafened");
  return {
    tip: t("quickSettings.readAloudHint"),
    status,
    blocked: blocksSwitch(availability),
  };
}
