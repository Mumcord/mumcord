import type { DragDropEvent } from "@tauri-apps/api/webview";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  getApi,
  type MumblePlugin,
  type MumblePluginInstallCandidate,
  type MumblePluginPermissionKind,
} from "../../api";
import { BetaBadge } from "../../components/BetaBadge";
import { hasNativeFileDrop, isOverRect, onNativeFileDrop, takesDrops } from "../chat/fileDrop";
import { Group } from "../settings/components/Section";
import { Switch } from "../settings/components/Switch";
import { failureKey } from "./errors";
import { pluginName } from "./format";
import { MumblePluginAudioDialog } from "./MumblePluginAudioDialog";
import { MumblePluginConsentDialog } from "./MumblePluginConsentDialog";
import { MumblePluginRow } from "./MumblePluginRow";
import { MumblePluginsWarningDialog } from "./MumblePluginsWarningDialog";
import { useMumblePlugins } from "./useMumblePlugins";
import "./mumblePlugins.css";

interface MumblePluginsGroupProps {
  /** The setting `mumblePluginsAllowed` (FR-19.1). */
  allowed: boolean;
  onAllowedChange: (allowed: boolean) => void;
}

/**
 * Settings → Plugins → "Mumble plugins" (spec 19, section 5): the global switch with its
 * warning, the installed native plugins with their states, and the install controls. A Mumble
 * plugin is a program with full access to the computer, so nothing is installed without the
 * consent dialog and every row carries the "Native · full access" chip.
 */
export function MumblePluginsGroup({ allowed, onAllowedChange }: MumblePluginsGroupProps) {
  const { t } = useTranslation("settings");
  const { overview, loadFailed, changes } = useMumblePlugins();
  const [warning, setWarning] = useState(false);
  const [candidate, setCandidate] = useState<MumblePluginInstallCandidate | null>(null);
  /** The plugin whose "Audio access" waits for its one-time confirmation (FR-19.51e). */
  const [audioAsk, setAudioAsk] = useState<MumblePlugin | null>(null);
  const [error, setError] = useState<ReturnType<typeof failureKey> | null>(null);
  const [dragOver, setDragOver] = useState(false);
  const zone = useRef<HTMLDivElement>(null);

  const disabledForRun = overview?.disabledForRun ?? false;
  const stopped = !allowed || disabledForRun;
  const canInstall = !stopped && overview !== null;

  const failed = (what: string) => (e: unknown) => {
    console.error(what, e);
    setError(failureKey(e));
  };

  /** Opens the consent dialog for an inspected file; `null` means the user picked nothing. */
  const offer = (inspected: Promise<MumblePluginInstallCandidate | null>) => {
    setError(null);
    inspected.then((found) => {
      if (found !== null) setCandidate(found);
    }, failed("Inspecting a Mumble plugin file failed"));
  };

  const setEnabled = (id: string, enabled: boolean) => {
    setError(null);
    getApi().mumblePluginsSetEnabled(id, enabled).catch(failed("Switching a Mumble plugin failed"));
  };

  const setPermission = (id: string, permission: MumblePluginPermissionKind, on: boolean) => {
    setError(null);
    getApi()
      .mumblePluginsSetPermission(id, permission, on)
      .catch(failed("Switching a Mumble plugin permission failed"));
  };

  const setSandbox = (id: string, on: boolean) => {
    setError(null);
    getApi()
      .mumblePluginsSetSandbox(id, on)
      .catch(failed("Switching a Mumble plugin sandbox failed"));
  };

  /** Like `setPermission`, but "Audio access" asks first the first time (FR-19.51e). */
  const askPermission = (
    plugin: MumblePlugin,
    permission: MumblePluginPermissionKind,
    on: boolean,
  ) => {
    if (permission === "audio" && on && !plugin.audioConfirmed) setAudioAsk(plugin);
    else setPermission(plugin.id, permission, on);
  };

  const remove = (id: string) => {
    setError(null);
    getApi().mumblePluginsRemove(id).catch(failed("Removing a Mumble plugin failed"));
  };

  const cancelCandidate = (token: string) => {
    setCandidate(null);
    getApi().mumblePluginsCancel(token).catch(failed("Cancelling a Mumble plugin install failed"));
  };

  // The drop listener lives as long as the group. As an effect event it sees the state of the
  // last commit right away: a ref synced in a passive effect lagged behind, so a drop just after
  // the list loaded still found the group unable to install and was ignored.
  const onDrop = useEffectEvent((event: DragDropEvent) => {
    if (event.type === "leave") {
      setDragOver(false);
      return;
    }
    const element = zone.current;
    const over =
      element !== null &&
      canInstall &&
      // Behind an open dialog the group takes no drop, like every other control of it.
      takesDrops(element) &&
      isOverRect(event.position, element.getBoundingClientRect(), window.devicePixelRatio);
    if (event.type !== "drop") {
      setDragOver(over);
      return;
    }
    setDragOver(false);
    const path = event.paths[0];
    if (over && path !== undefined) offer(getApi().mumblePluginsInspect(path));
  });
  useEffect(() => {
    if (!hasNativeFileDrop()) return;
    return onNativeFileDrop((event) => {
      onDrop(event);
    });
  }, []);

  return (
    <Group title={t("mumblePlugins.title")} icon="box" badge={<BetaBadge />} wide>
      <div
        ref={zone}
        className={dragOver ? "mumble-plugins mumble-plugins--drag" : "mumble-plugins"}
      >
        <p className="settings-hint">{t("mumblePlugins.description")}</p>
        <Switch
          label={t("mumblePlugins.allow")}
          checked={allowed}
          onChange={(on) => {
            if (on) setWarning(true);
            else onAllowedChange(false);
          }}
        />
        {disabledForRun && (
          <p role="status" className="plugins-banner">
            {t("mumblePlugins.disabledForRun")}
          </p>
        )}
        {!allowed && <p className="settings-hint">{t("mumblePlugins.turnedOff")}</p>}
        {overview === null && !loadFailed && (
          <p className="settings-hint">{t("mumblePlugins.loading")}</p>
        )}
        {overview?.plugins.length === 0 && (
          <p className="settings-hint">{t("mumblePlugins.none")}</p>
        )}
        {overview !== null && overview.plugins.length > 0 && (
          <ul className="mumble-plugins__list" aria-label={t("mumblePlugins.listLabel")}>
            {overview.plugins.map((plugin) => (
              <MumblePluginRow
                key={plugin.id}
                plugin={plugin}
                stopped={stopped}
                onSetEnabled={(enabled) => {
                  setEnabled(plugin.id, enabled);
                }}
                onSetPermission={(permission, on) => {
                  askPermission(plugin, permission, on);
                }}
                onSetSandbox={(on) => {
                  setSandbox(plugin.id, on);
                }}
                onReview={() => {
                  offer(getApi().mumblePluginsApproveChanged(plugin.id));
                }}
                onRemove={() => {
                  remove(plugin.id);
                }}
              />
            ))}
          </ul>
        )}
        <div className="mumble-plugins__install">
          <button
            type="button"
            className="settings-button"
            disabled={!canInstall}
            onClick={() => {
              offer(
                getApi().mumblePluginsPick(
                  t("mumblePlugins.pickTitle"),
                  t("mumblePlugins.pickFilter"),
                ),
              );
            }}
          >
            {t("mumblePlugins.install")}
          </button>
          <span
            className={
              canInstall ? "mumble-plugins__drop" : "mumble-plugins__drop mumble-plugins__drop--off"
            }
          >
            {t("mumblePlugins.dropHint")}
          </span>
        </div>
        {loadFailed && (
          <p role="alert" className="settings-error">
            {t("mumblePlugins.loadFailed")}
          </p>
        )}
        {error !== null && (
          <p role="alert" className="settings-error">
            {t(error)}
          </p>
        )}
        {/* State changes and the open drop zone, for screen readers (section 5). */}
        <p role="status" className="visually-hidden">
          {dragOver
            ? t("mumblePlugins.dropActive")
            : changes
                .map(({ name, what }) =>
                  what === "installed" || what === "removed"
                    ? t(`mumblePlugins.announce.${what}`, { name })
                    : t(`mumblePlugins.statusLong.${what}`, { name }),
                )
                .join(" ")}
        </p>
      </div>
      {warning && (
        <MumblePluginsWarningDialog
          onCancel={() => {
            setWarning(false);
          }}
          onConfirm={() => {
            setWarning(false);
            onAllowedChange(true);
          }}
        />
      )}
      {audioAsk !== null && (
        <MumblePluginAudioDialog
          name={pluginName(audioAsk)}
          onCancel={() => {
            setAudioAsk(null);
          }}
          onConfirm={() => {
            setAudioAsk(null);
            setPermission(audioAsk.id, "audio", true);
          }}
        />
      )}
      {candidate !== null && (
        <MumblePluginConsentDialog
          candidate={candidate}
          onInstalled={() => {
            setCandidate(null);
          }}
          onCancel={() => {
            cancelCandidate(candidate.token);
          }}
        />
      )}
    </Group>
  );
}
