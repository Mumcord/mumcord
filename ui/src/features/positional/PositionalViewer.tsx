/**
 * The positional audio viewer (spec 25, FR-25.1–FR-25.19): a dialog in the main window that
 * shows where the people you hear are around you, the state of the position source and your own
 * raw game data. Presentation only; the snapshot comes from `usePositionalViewerSnapshot`.
 */
import { useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { getApi, type PositionalSettings, type ViewerOrientation } from "../../api";
import { useServerStateOf, useVoiceServerId } from "../channels/serverStore";
import { openSettingsAt } from "../settings/settingsOpener";
import { ViewerDetails } from "./ViewerDetails";
import { ViewerList } from "./ViewerList";
import { ViewerMap } from "./ViewerMap";
import type { ViewerData as Viewer } from "./viewerModel";
import {
  closePositionalViewer,
  usePositionalViewerOpen,
  usePositionalViewerSnapshot,
} from "./viewerStore";
import "../app/app.css";
import "./positionalViewer.css";

/** The wiki page behind "Learn which games work" (Q6). */
export const GAMES_WIKI_URL = "https://github.com/Mumcord/mumcord/wiki/Positional-audio";

const ORIENTATIONS: readonly ViewerOrientation[] = ["facingUp", "northUp"];

/** Changes positional settings on top of the stored ones, so a change elsewhere is kept. */
async function changePositional(patch: Partial<PositionalSettings>): Promise<void> {
  const api = getApi();
  const current = await api.settingsGet();
  await api.settingsUpdate({ ...current, positional: { ...current.positional, ...patch } });
}

/** Mounted once in the main window; shows the viewer while it is open. */
export function PositionalViewerHost() {
  const open = usePositionalViewerOpen();
  return open
    ? createPortal(<PositionalViewer onClose={closePositionalViewer} />, document.body)
    : null;
}

export function PositionalViewer({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation("settings");
  const viewer = usePositionalViewerSnapshot();
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const listId = useId();
  const talking = useServerStateOf(useVoiceServerId()).talking;
  const [orientation, setOrientation] = useState<ViewerOrientation>("facingUp");

  useEffect(() => {
    let active = true;
    getApi()
      .settingsGet()
      .then(
        (settings) => {
          if (active) setOrientation(settings.positional.viewerOrientation);
        },
        (error: unknown) => {
          console.error("Reading the viewer orientation failed", error);
        },
      );
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    dialog.showModal();
    // Escape closes; the host returns the focus to the opener.
    const onCancel = (event: Event) => {
      event.preventDefault();
      onClose();
    };
    dialog.addEventListener("cancel", onCancel);
    return () => {
      dialog.removeEventListener("cancel", onCancel);
      if (dialog.open) dialog.close();
    };
  }, [onClose]);

  const pickOrientation = (next: ViewerOrientation) => {
    setOrientation(next);
    changePositional({ viewerOrientation: next }).catch((error: unknown) => {
      console.error("Saving the viewer orientation failed", error);
    });
  };

  return (
    <dialog ref={ref} className="app-dialog pos-viewer" aria-labelledby={titleId}>
      <div className="pos-viewer__head">
        <h2 id={titleId} className="pos-viewer__title">
          {t("positional.viewer.title")}
        </h2>
        {viewer !== null && <StatusChip viewer={viewer} />}
        <button
          type="button"
          className="pos-viewer__close"
          aria-label={t("positional.viewer.close")}
          onClick={onClose}
        >
          <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" focusable="false">
            <path d="M6 6l12 12M18 6L6 18" stroke="currentColor" strokeWidth="2" />
          </svg>
        </button>
      </div>
      {viewer !== null && (
        <ViewerBody
          viewer={viewer}
          orientation={orientation}
          talking={talking}
          listId={listId}
          onOrientation={pickOrientation}
          onClose={onClose}
        />
      )}
    </dialog>
  );
}

function StatusChip({ viewer }: { viewer: Viewer }) {
  const { t } = useTranslation("settings");
  const active = viewer.enabled && viewer.source !== null;
  let text = t("positional.none");
  if (active && viewer.source !== null) {
    text =
      viewer.game === null
        ? viewer.source
        : t("positional.viewer.chip", { source: viewer.source, game: viewer.game });
  }
  return (
    <span className="pos-viewer__chip" data-active={active || undefined}>
      <span className="pos-viewer__dot" aria-hidden="true" />
      {text}
    </span>
  );
}

function ViewerBody({
  viewer,
  orientation,
  talking,
  listId,
  onOrientation,
  onClose,
}: {
  viewer: Viewer;
  orientation: ViewerOrientation;
  talking: ReadonlySet<number>;
  listId: string;
  onOrientation: (next: ViewerOrientation) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation("settings");
  const radioName = useId();
  if (!viewer.enabled) {
    return (
      <div className="pos-viewer__state">
        <p className="pos-viewer__state-title">{t("positional.viewer.off")}</p>
        <button
          type="button"
          className="button button--primary"
          onClick={() => {
            changePositional({ enabled: true }).catch((error: unknown) => {
              console.error("Turning on positional audio failed", error);
            });
          }}
        >
          {t("positional.viewer.turnOn")}
        </button>
      </div>
    );
  }
  if (viewer.source === null) {
    return (
      <div className="pos-viewer__state">
        <svg className="pos-viewer__waiting" viewBox="-50 -50 100 100" aria-hidden="true">
          <circle r={45} />
          <circle r={28} />
          <circle r={10} data-centre />
        </svg>
        <p className="pos-viewer__state-title">{t("positional.viewer.waiting")}</p>
        <p className="pos-viewer__state-text">{t("positional.viewer.waitingHint")}</p>
        <span className="pos-viewer__chip">
          <span className="pos-viewer__dot" aria-hidden="true" />
          {t("positional.none")}
        </span>
        <div className="pos-viewer__actions">
          <button
            type="button"
            className="button"
            onClick={() => {
              onClose();
              openSettingsAt({ section: "gaming", group: "gamePlugins.title" });
            }}
          >
            {t("positional.viewer.gamePlugins")}
          </button>
          <button
            type="button"
            className="button button--primary"
            onClick={() => {
              getApi()
                .openLink(GAMES_WIKI_URL)
                .catch((error: unknown) => {
                  console.error("Opening the wiki page failed", error);
                });
            }}
          >
            {t("positional.viewer.learnGames")}
          </button>
        </div>
      </div>
    );
  }
  const min = Math.round(viewer.minDistance);
  const max = Math.round(viewer.maxDistance);
  return (
    <>
      <div className="pos-viewer__main">
        <ViewerMap viewer={viewer} orientation={orientation} talking={talking} />
        <ViewerList viewer={viewer} talking={talking} headingId={listId} />
      </div>
      <div className="pos-viewer__foot">
        <div
          className="pos-viewer__seg"
          role="radiogroup"
          aria-label={t("positional.viewer.orientation")}
        >
          {ORIENTATIONS.map((value) => (
            <OrientationRadio
              key={value}
              name={radioName}
              value={value}
              checked={orientation === value}
              onPick={onOrientation}
            />
          ))}
        </div>
        <span>{t("positional.viewer.range", { min, max })}</span>
        <span className="pos-viewer__legend">
          <span>{t("positional.viewer.legendCone")}</span>
          <span>{t("positional.viewer.legendRing")}</span>
        </span>
      </div>
      {viewer.own !== null && <ViewerDetails own={viewer.own} />}
    </>
  );
}

/** One option of the orientation switch: a native radio, so arrow keys switch (section 5.4). */
function OrientationRadio({
  name,
  value,
  checked,
  onPick,
}: {
  name: string;
  value: ViewerOrientation;
  checked: boolean;
  onPick: (next: ViewerOrientation) => void;
}) {
  const { t } = useTranslation("settings");
  return (
    <label className="pos-viewer__seg-option" data-checked={checked || undefined}>
      <input
        type="radio"
        name={name}
        value={value}
        checked={checked}
        onChange={() => {
          onPick(value);
        }}
      />
      {t(`positional.viewer.${value}`)}
    </label>
  );
}
