import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { getApi } from "../../api";
import { bindListenNotices } from "./notices";

/** Mounted once: turns the engine's notices about listening into toasts. */
export function ListenNotices() {
  const { t } = useTranslation("listen");
  useEffect(() => bindListenNotices(getApi(), () => t), [t]);
  return null;
}
