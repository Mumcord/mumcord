import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { BetaBadge } from "../../../components/BetaBadge";
import { usePositionalStatus } from "../../positional/usePositionalStatus";
import { openPositionalViewer } from "../../positional/viewerStore";
import { useIsMacos } from "../../../api/useIsMacos";
import { useActionKey } from "../../hotkeys/defaultHotkeys";
import { keyParts } from "../../hotkeys/hotkeyKeys";
import { useSettingsNavigation } from "../settingsNavigation";
import { Group } from "../components/Section";
import { Switch } from "../components/Switch";
import type { SettingsSectionProps } from "./types";
import "./hotkeys.css";

/** Largest distance the engine accepts, in metres. */
const MAX_DISTANCE = 1000;

/** Parses a distance field; `null` for empty or non-numeric text. */
function parse(text: string): number | null {
  if (text.trim() === "") return null;
  const value = Number(text);
  return Number.isFinite(value) ? value : null;
}

/** The engine's rule: 0 <= min, max >= min + 1, max <= 1000. */
function validDistances(min: number | null, max: number | null): boolean {
  return min !== null && max !== null && min >= 0 && max >= min + 1 && max <= MAX_DISTANCE;
}

/**
 * The key of "Toggle positional audio" (FR-25.24). Only shown here; "Change…" jumps to its row
 * in Settings → Hotkeys, the one place to set it.
 */
function ToggleHotkeyLine() {
  const { t } = useTranslation("settings");
  const key = useActionKey("togglePositional");
  const macos = useIsMacos();
  const navigation = useSettingsNavigation();
  const labelId = useId();
  const action = t("hotkeys.action.togglePositional");
  return (
    <div className="settings-positional-hotkey">
      <span id={labelId}>{action}</span>
      {key === null ? (
        <span className="settings-hint">{t("hotkeys.notSet")}</span>
      ) : (
        <span>
          <span className="visually-hidden">{keyParts(key, macos).join(" + ")}</span>
          <span aria-hidden="true" className="hotkey-row__chips">
            {keyParts(key, macos).map((part, i) => (
              <span key={i}>
                {i > 0 && <span className="hotkey-row__plus">+</span>}
                <kbd className="settings-kbd">{part}</kbd>
              </span>
            ))}
          </span>
        </span>
      )}
      {navigation !== null && (
        <button
          type="button"
          className="button"
          aria-describedby={labelId}
          onClick={() => {
            navigation.jumpTo({
              section: "voiceAudio",
              group: "sections.hotkeys",
              control: "hotkeys.action.togglePositional",
            });
          }}
        >
          {t("positional.changeHotkey")}
        </button>
      )}
    </div>
  );
}

/** What the status line says (FR-1.43). */
function useStatusLine(): string | null {
  const { t } = useTranslation("settings");
  const status = usePositionalStatus();
  if (status === null) return null;
  if (status.source === null) return t("positional.none");
  return status.game === null
    ? t("positional.source", { source: status.source })
    : t("positional.sourceGame", { source: status.source, game: status.game });
}

/**
 * Positional audio (FR-1.41, FR-1.43, FR-25.26): on/off, the distance range, where positions
 * come from right now and the button that opens the viewer. The same switch is in the quick settings. The game plugins have their
 * own group next to this one.
 */
export function PositionalGroup({ settings, update }: SettingsSectionProps) {
  const { t } = useTranslation("settings");
  const { enabled, minDistance, maxDistance } = settings.positional;
  const [min, setMin] = useState(String(minDistance ?? ""));
  const [max, setMax] = useState(String(maxDistance ?? ""));
  const minId = useId();
  const maxId = useId();
  const errorId = useId();
  const line = useStatusLine();
  const valid = validDistances(parse(min), parse(max));

  // Only a valid pair is saved; invalid text stays in the fields with an error beside it.
  const edit = (nextMin: string, nextMax: string) => {
    setMin(nextMin);
    setMax(nextMax);
    const low = parse(nextMin);
    const high = parse(nextMax);
    if (validDistances(low, high)) {
      update({ positional: { ...settings.positional, minDistance: low, maxDistance: high } });
    }
  };

  return (
    <Group
      title={t("positional.title")}
      icon="compass"
      badge={<BetaBadge />}
      info={t("positional.betaHint")}
    >
      <Switch
        label={t("positional.switch")}
        badge={<BetaBadge />}
        description={t("positional.hint")}
        checked={enabled}
        onChange={(on) => {
          update({ positional: { ...settings.positional, enabled: on } });
        }}
      />
      <div className="settings-field-row">
        <div className="settings-control-row">
          <label htmlFor={minId}>{t("positional.minDistance")}</label>
          <input
            id={minId}
            type="number"
            className="settings-input settings-input--compact"
            min={0}
            max={MAX_DISTANCE}
            step="any"
            value={min}
            aria-invalid={!valid}
            aria-describedby={valid ? undefined : errorId}
            onChange={(event) => {
              edit(event.target.value, max);
            }}
          />
        </div>
        <div className="settings-control-row">
          <label htmlFor={maxId}>{t("positional.maxDistance")}</label>
          <input
            id={maxId}
            type="number"
            className="settings-input settings-input--compact"
            min={1}
            max={MAX_DISTANCE}
            step="any"
            value={max}
            aria-invalid={!valid}
            aria-describedby={valid ? undefined : errorId}
            onChange={(event) => {
              edit(min, event.target.value);
            }}
          />
        </div>
      </div>
      {!valid && (
        <p id={errorId} role="alert" className="settings-error">
          {t("positional.invalid")}
        </p>
      )}
      <ToggleHotkeyLine />
      <div className="settings-positional-status">
        {line !== null && (
          <p className="settings-hint" role="status">
            {line}
          </p>
        )}
        <button
          type="button"
          className="button"
          onClick={(event) => {
            openPositionalViewer(event.currentTarget);
          }}
        >
          {t("positional.showViewer")}
        </button>
      </div>
    </Group>
  );
}
