/**
 * The "Mumbot", "Mumbot version", "Mumpeer relay" and "Mumpeer version" lines of the server info
 * panel (FR-4.9, FR-4.10, FR-4.20, #959) with the trust prompt after a relay change and "Forget
 * relay" for a pinned relay. For admins the version lines carry the update hint of spec 18.
 * Reading these values sends nothing to the server.
 */
import { useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type CompanionUpdate, type RelayInfo, type RelayUse } from "../../api";
import { useServerStateOf } from "../channels/serverStore";
import { CompanionVersion, mumbotVersions, useCompanionUpdates } from "../updates/companion";
import { relayReasonText } from "./relayReason";
import { useRelayInfo } from "./useRelayInfo";
import "./p2p.css";

const USE_KEY: Record<RelayUse, "images" | "files" | "screen" | "cameras"> = {
  images: "images",
  files: "files",
  screenShare: "screen",
  cameras: "cameras",
};
const USE_ORDER: RelayUse[] = ["images", "files", "screenShare", "cameras"];

export type RelayAction = "trustNew" | "keepBlocked" | "forget";

type RowComponent = (props: { label: string; children: ReactNode }) => ReactNode;

/** Live rows for `serverId`; nothing until the first read answered. */
export function RelayRows({ serverId, Row }: { serverId: number | null; Row: RowComponent }) {
  const info = useRelayInfo(serverId);
  const [failed, setFailed] = useState(false);
  const { users } = useServerStateOf(serverId);
  const mumbot = useMemo(() => mumbotVersions(users.values()), [users]);
  const serverIds = useMemo(() => (serverId === null ? [] : [serverId]), [serverId]);
  const companions = useCompanionUpdates(serverIds);
  if (serverId === null || info === null) return null;

  const run = (action: RelayAction) => {
    setFailed(false);
    const api = getApi();
    const call =
      action === "trustNew"
        ? api.relayTrustNew(serverId)
        : action === "keepBlocked"
          ? api.relayKeepBlocked(serverId)
          : api.relayForget(serverId);
    call.catch((error: unknown) => {
      console.error(`Relay action ${action} failed`, error);
      setFailed(true);
    });
  };
  return (
    <RelayRowsView
      info={info}
      mumbot={mumbot}
      companions={companions.get(serverId) ?? []}
      failed={failed}
      onAction={run}
      Row={Row}
    />
  );
}

export function RelayRowsView({
  info,
  mumbot = null,
  companions = [],
  failed,
  onAction,
  Row,
}: {
  info: RelayInfo;
  /** The running Mumbot version for everyone; `null` when no Mumbot is connected. */
  mumbot?: { version: string | null } | null;
  /** Update hints, only ever delivered to admins of the server (spec 18, FR-18.4). */
  companions?: readonly CompanionUpdate[];
  failed: boolean;
  onAction: (action: RelayAction) => void;
  Row: RowComponent;
}) {
  const { t } = useTranslation("p2p");
  const { t: tServers } = useTranslation("servers");
  const { status } = info;
  // Only a usable relay has uses worth listing (FR-7.7).
  const allowed = USE_ORDER.filter((use) => info.uses.includes(use))
    .map((use) => tServers(`relayAllows.${USE_KEY[use]}`))
    .join(" · ");
  const bots =
    info.bots.length > 0 ? t("relay.yesNamed", { names: info.bots.join(", ") }) : t("relay.no");
  // A pin exists once a relay was accepted; a changed relay offers its own choices instead.
  const canForget = info.firstSeen !== null && status.kind !== "untrusted";

  let state: ReactNode;
  switch (status.kind) {
    case "none":
      state = t("relay.no");
      break;
    case "available":
      state = info.host ? t("relay.availableAt", { host: info.host }) : t("relay.available");
      break;
    case "unavailable":
      state = t("relay.unavailable", { reason: relayReasonText(t, status.reason) });
      break;
    case "untrusted":
      state = (
        <>
          {t("relay.untrusted")}
          <span className="relay-rows__note">{t("relay.changed")}</span>
        </>
      );
      break;
    case "conflict":
      state = t("reason.conflict");
      break;
  }

  const button = (action: RelayAction) => (
    <button
      type="button"
      className="button"
      onClick={() => {
        onAction(action);
      }}
    >
      {t(`relay.${action}`)}
    </button>
  );

  return (
    <>
      <Row label={t("relay.mumbot")}>{bots}</Row>
      {mumbot !== null && (
        <Row label={t("relay.mumbotVersion")}>
          <CompanionVersion
            version={mumbot.version}
            update={companions.find((update) => update.companion === "mumbot")}
          />
        </Row>
      )}
      <Row label={t("relay.relay")}>
        {state}
        {(status.kind === "untrusted" || canForget) && (
          <span className="relay-rows__actions">
            {status.kind === "untrusted" && button("trustNew")}
            {status.kind === "untrusted" && !status.keptBlocked && button("keepBlocked")}
            {canForget && button("forget")}
          </span>
        )}
        {failed && (
          <span className="relay-rows__error" role="alert">
            {t("relay.actionFailed")}
          </span>
        )}
      </Row>
      {info.host !== null && (
        <Row label={t("relay.mumpeerVersion")}>
          <CompanionVersion
            version={info.version}
            update={companions.find((update) => update.companion === "mumpeer")}
          />
        </Row>
      )}
      {status.kind === "available" && allowed !== "" && (
        <Row label={tServers("relayAllows.label")}>{allowed}</Row>
      )}
    </>
  );
}
