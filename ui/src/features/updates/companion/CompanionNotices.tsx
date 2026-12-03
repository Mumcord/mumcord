import { useEffect, useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";
import { announce } from "../../../a11y";
import { getApi } from "../../../api";
import { useServers as useConnectedServers } from "../../channels/serverStore";
import { useServers as useSavedServers } from "../../servers/store";
import { CompanionNoticeView } from "./CompanionNoticeView";
import { noticeCompanions, noticeTitle } from "./notice";
import { useCompanionUpdates } from "./useCompanionUpdates";
import "./companion.css";

/**
 * One notice per connected server whose companions are outdated and which the user administers
 * (spec 18, FR-18.13). The backend decides who is told; this only shows what it delivers.
 */
export function CompanionNotices() {
  const { t } = useTranslation("appwindow");
  const connected = useConnectedServers();
  const saved = useSavedServers().servers;
  const serverIds = useMemo(() => [...connected.keys()].sort((a, b) => a - b), [connected]);
  const updates = useCompanionUpdates(serverIds);

  const notices = serverIds.flatMap((serverId) => {
    const companions = noticeCompanions(updates.get(serverId) ?? []);
    if (companions.length === 0) return [];
    const serverName = saved.find((server) => server.id === serverId)?.label ?? "";
    return [{ serverId, serverName, companions }];
  });

  // Announced politely once per appearance; the notice itself never takes focus (FR-18.15).
  const announced = useRef(new Set<string>());
  const titles = notices.map((notice) => ({
    key: `${String(notice.serverId)}:${notice.companions
      .map(({ update, latest }) => `${update.companion}@${latest}`)
      .join(",")}`,
    title: noticeTitle(t, notice.companions, notice.serverName),
  }));
  const titlesKey = JSON.stringify(titles);
  useEffect(() => {
    const current = JSON.parse(titlesKey) as { key: string; title: string }[];
    for (const { key, title } of current) {
      if (!announced.current.has(key)) announce(title);
    }
    announced.current = new Set(current.map(({ key }) => key));
  }, [titlesKey]);

  return (
    <div className="cmp-notices">
      {notices.map((notice) => (
        <CompanionNoticeView
          key={notice.serverId}
          serverName={notice.serverName}
          companions={notice.companions}
          onDismiss={() => {
            getApi()
              .companionUpdatesDismiss(notice.serverId)
              .catch((error: unknown) => {
                console.error("Dismissing the companion notice failed", error);
              });
          }}
        />
      ))}
    </div>
  );
}
