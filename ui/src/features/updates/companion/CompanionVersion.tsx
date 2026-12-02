import { useTranslation } from "react-i18next";
import type { CompanionUpdate } from "../../../api";
import { CompanionIcon, type CompanionIconKind } from "./CompanionIcon";
import { COMPANION_PRODUCT } from "./products";
import { ReleaseNotesLink } from "./ReleaseNotesLink";
import "./companion.css";

function Hint({ icon, text }: { icon: CompanionIconKind; text: string }) {
  return (
    <span className="cmp-hint">
      {" · "}
      <CompanionIcon kind={icon} />
      {text}
    </span>
  );
}

/**
 * The value of a "Mumbot version" or "Mumpeer version" row in the server info (spec 18, section
 * 5.1). Everyone sees the plain `version`; `update` is only ever present for admins and adds the
 * hint behind it. Version texts come from the server and are shown as plain text.
 */
export function CompanionVersion(props: {
  /** The running version as announced; `null` when the companion announces none. */
  version: string | null;
  update: CompanionUpdate | undefined;
}) {
  const { t } = useTranslation("p2p");
  const { t: tServers } = useTranslation("servers");
  const { version, update } = props;
  if (update === undefined) return <>{version ?? tServers("serverInfo.none")}</>;

  const product = COMPANION_PRODUCT[update.companion];
  const link = update.releaseUrl !== null && update.latest !== null && (
    <span className="cmp-link-line">
      <ReleaseNotesLink product={product} latest={update.latest} url={update.releaseUrl} />
    </span>
  );
  switch (update.state) {
    case "upToDate":
      return (
        <>
          {version ?? update.running}
          <Hint icon="ok" text={t("companion.upToDate")} />
        </>
      );
    case "outdated":
      return (
        <>
          {version ?? update.running}
          <Hint
            icon={update.security ? "warning" : "info"}
            text={t(
              update.security ? "companion.securityUpdateAvailable" : "companion.updateAvailable",
              { latest: update.latest ?? "" },
            )}
          />
          {link}
        </>
      );
    case "unknown":
      return (
        <>
          {t("companion.unknown")}
          {update.hint && (
            <Hint
              icon="info"
              text={t(
                update.companion === "mumbot"
                  ? "companion.updateRecommended"
                  : "companion.needsNewer",
              )}
            />
          )}
          {link}
        </>
      );
  }
}
