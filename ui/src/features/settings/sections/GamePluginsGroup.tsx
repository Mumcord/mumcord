import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type GamePluginConsent, type GamePlugins } from "../../../api";
import { BetaBadge } from "../../../components/BetaBadge";
import "../../mumblePlugins/mumblePlugins.css";
import { Group } from "../components/Section";
import { GamePluginConsentDialog } from "./GamePluginConsentDialog";
import { GamePluginRow } from "./GamePluginRow";
import { needsConsent } from "./gamePluginTexts";

type Failure = "load" | "switch";

/** The Game plugins, kept up to date while the group is shown. */
function useGamePlugins() {
  const [overview, setOverview] = useState<GamePlugins | null>(null);
  const [error, setError] = useState<Failure | null>(null);
  const [busy, setBusy] = useState(false);

  const reload = useCallback(() => {
    getApi()
      .gamePluginsList()
      .then(setOverview, (e: unknown) => {
        console.error("Listing the game plugins failed", e);
        setError("load");
      });
  }, []);

  useEffect(() => {
    reload();
    // States change by themselves: a plugin finds its game, crashes or stops.
    return getApi().on("gamePluginsChanged", reload);
  }, [reload]);

  const run = (request: Promise<GamePlugins>) => {
    setError(null);
    setBusy(true);
    request
      .then(setOverview, (e: unknown) => {
        console.error("Switching a game plugin failed", e);
        setError("switch");
      })
      .finally(() => {
        setBusy(false);
      });
  };

  return { overview, setOverview, error, setError, busy, run };
}

/**
 * Positional audio sources (FR-1.42b, spec 19 section 16): the official Mumble game plugins,
 * each turned on individually. A file is confirmed once before it first runs, and plugins run in
 * helper processes. Plugin names come from third-party libraries and are shown as plain text.
 */
export function GamePluginsGroup() {
  const { t } = useTranslation("settings");
  const { overview, setOverview, error, setError, busy, run } = useGamePlugins();
  const [consent, setConsent] = useState<GamePluginConsent | null>(null);
  const [noticeClosed, setNoticeClosed] = useState(false);
  const plugins = overview?.plugins ?? null;

  const onSwitch = (id: string, on: boolean) => {
    const plugin = plugins?.find((p) => p.id === id);
    if (on && plugin && needsConsent(plugin)) {
      setError(null);
      getApi()
        .gamePluginConsent(id)
        .then(setConsent, (e: unknown) => {
          console.error("Reading a game plugin file failed", e);
          setError("switch");
        });
      return;
    }
    run(getApi().gamePluginSetEnabled(id, on));
  };

  const cancelConsent = () => {
    if (consent) {
      getApi()
        .gamePluginConsentCancel(consent.token)
        .catch((e: unknown) => {
          console.error("Forgetting a game plugin file failed", e);
        });
    }
    setConsent(null);
  };

  const dismissNotice = () => {
    setNoticeClosed(true);
    getApi()
      .gamePluginsNoticeDismiss()
      .catch((e: unknown) => {
        console.error("Closing the game plugin notice failed", e);
      });
  };

  return (
    <Group
      title={t("gamePlugins.title")}
      icon="box"
      badge={<BetaBadge />}
      info={`${t("gamePlugins.explanation")} ${t("gamePlugins.antiCheat")}`}
      wide
    >
      {overview?.notice === true && !noticeClosed && (
        <div className="game-plugins__notice" role="note">
          <p>{t("gamePlugins.notice.text")}</p>
          <button type="button" className="settings-button" onClick={dismissNotice}>
            {t("gamePlugins.notice.gotIt")}
          </button>
        </div>
      )}
      {overview?.disabledForRun === true && (
        <p className="settings-hint">{t("gamePlugins.disabledForRun")}</p>
      )}
      {plugins === null && error === null && (
        <p className="settings-hint">{t("gamePlugins.loading")}</p>
      )}
      {plugins?.length === 0 && <p className="settings-hint">{t("gamePlugins.none")}</p>}
      {plugins !== null && plugins.length > 0 && (
        <ul className="mumble-plugins mumble-plugins__list" aria-label={t("gamePlugins.listLabel")}>
          {plugins.map((p) => (
            <GamePluginRow
              key={p.id}
              plugin={p}
              disabled={busy}
              onSwitch={(on) => {
                onSwitch(p.id, on);
              }}
            />
          ))}
        </ul>
      )}
      <p className="settings-hint">{t("gamePlugins.mumblePluginsHint")}</p>
      {error !== null && (
        <p role="alert" className="settings-error">
          {t(error === "load" ? "gamePlugins.loadFailed" : "gamePlugins.switchFailed")}
        </p>
      )}
      {consent !== null && (
        <GamePluginConsentDialog
          consent={consent}
          onApproved={(updated) => {
            setConsent(null);
            setOverview(updated);
          }}
          onCancel={cancelConsent}
        />
      )}
    </Group>
  );
}
