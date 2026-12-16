import { useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import { ContextMenu, type MenuItem, type MenuPosition } from "../../../../components/ContextMenu";
import type { SoundSource } from "./soundSources";
import { THEME_LABELS } from "./soundTexts";

const UPLOAD = "M12 15V3M7 8l5-5 5 5M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4";
const UNDO = "M3 7v6h6M3 13a9 9 0 1 0 3-7L3 9";

/** The name of a source as the row and the "Reset to" entry say it. */
function useSourceName(source: SoundSource): string {
  const { t } = useTranslation("settings");
  if (source.kind === "pack") return source.pack.manifest.name;
  if (source.kind === "theme") return t(THEME_LABELS[source.theme]);
  return source.own.fileName;
}

/** The line under an event's label: where its sound comes from (FR-1.27b). */
export function SoundSourceNote({ source }: { source: SoundSource }) {
  const { t } = useTranslation("settings");
  const name = useSourceName(source);
  const bold = { b: <b /> };
  return (
    <span className={`snd-source snd-source--${source.kind}`}>
      <span className="snd-source__dot" aria-hidden="true" />
      {source.kind === "custom" ? (
        t("sounds.source.custom", { file: name })
      ) : source.kind === "theme" && source.notIn !== null ? (
        <Trans
          t={t}
          i18nKey="sounds.source.themeNotIn"
          values={{ theme: name, pack: source.notIn.manifest.name }}
          components={bold}
        />
      ) : (
        <Trans t={t} i18nKey="sounds.source.from" values={{ source: name }} components={bold} />
      )}
    </span>
  );
}

/** "Custom" marker next to the label of an event with an own sound. */
export function CustomBadge() {
  const { t } = useTranslation("settings");
  return <span className="snd-custom">{t("sounds.custom")}</span>;
}

/**
 * The ⋯ button of an event row: "Replace sound" always, "Reset to <source>" once the event has
 * an own sound. `resetTo` names the source it then plays again.
 */
export function EventSoundMenu({
  label,
  resetTo,
  onReplace,
  onReset,
}: {
  label: string;
  resetTo: SoundSource | null;
  onReplace: () => void;
  onReset: () => void;
}) {
  const { t } = useTranslation("settings");
  const [menu, setMenu] = useState<MenuPosition | null>(null);
  const resetName = useSourceName(resetTo ?? { kind: "theme", theme: "rich", notIn: null });
  const items: MenuItem[] = [{ label: t("sounds.replace"), icon: UPLOAD, onSelect: onReplace }];
  if (resetTo !== null) {
    items.push({
      label: t("sounds.resetTo", { source: resetName }),
      icon: UNDO,
      onSelect: onReset,
    });
  }
  return (
    <>
      <button
        type="button"
        className="snd-more"
        aria-label={t("sounds.moreFor", { event: label })}
        aria-haspopup="menu"
        aria-expanded={menu !== null}
        onClick={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          setMenu({ x: box.left, y: box.bottom, opener: event.currentTarget });
        }}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="5" cy="12" r="1.6" />
          <circle cx="12" cy="12" r="1.6" />
          <circle cx="19" cy="12" r="1.6" />
        </svg>
      </button>
      {menu && (
        <ContextMenu
          menu={menu}
          label={t("sounds.moreFor", { event: label })}
          items={items}
          onClose={() => {
            setMenu(null);
          }}
        />
      )}
    </>
  );
}
