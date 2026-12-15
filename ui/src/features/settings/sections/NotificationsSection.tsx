import { useId } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type EventNotify, type NotifyEvent, type SoundTheme } from "../../../api";
import {
  choicesOf,
  defaultEvents,
  EVENT_GROUPS,
  hasNotification,
} from "../../notifications/events";
import { Group } from "../components/Section";
import { ChangedBadge } from "../components/SettingBadges";
import type { SettingsSectionProps } from "./types";
import "./notifications.css";

const SOUND_THEMES: readonly SoundTheme[] = ["rich", "classic"];
const THEME_LABELS: Record<SoundTheme, string> = {
  classic: "sounds.themeClassic",
  rich: "sounds.themeRich",
};

function preview(play: () => Promise<null>, what: string): void {
  play().catch((error: unknown) => {
    console.error(`Previewing ${what} failed`, error);
  });
}

/** Round ▶ button of the previews (#1114). */
function PlayButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button type="button" className="ntf-play" aria-label={label} onClick={onClick}>
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d="M8 5v14l11-7z" />
      </svg>
    </button>
  );
}

/**
 * Sounds (#1115): the sound theme as cards, each with its preview, and the notification volume.
 * The cards are the place the sound packs of #1113 join later.
 */
export function SoundsCard({ settings, update }: SettingsSectionProps) {
  const { t } = useTranslation("settings");
  const themeTitleId = useId();
  const themeHintId = useId();
  const volumeId = useId();
  const volumeHintId = useId();
  const volume = settings.notificationVolume;
  const shown = t("audio.percentValue", { percent: volume });
  const themeLabel = t("sounds.theme");
  const volumeLabel = t("sounds.volume");
  return (
    <Group title={t("sounds.title")} icon="volume" wide>
      <div className="ntf-theme">
        <p className="upd-settings-row__title">
          <span id={themeTitleId}>{themeLabel}</span>
          <span className="setting-badges">
            <ChangedBadge label={themeLabel} />
          </span>
        </p>
        <p id={themeHintId} className="settings-hint">
          {t("sounds.previewHint")}
        </p>
        <div
          className="ntf-theme__cards"
          role="radiogroup"
          aria-labelledby={themeTitleId}
          aria-describedby={themeHintId}
        >
          {SOUND_THEMES.map((theme) => {
            const name = t(THEME_LABELS[theme]);
            const on = settings.soundTheme === theme;
            return (
              <div key={theme} className={`ntf-theme-card${on ? " ntf-theme-card--on" : ""}`}>
                <label className="ntf-theme-card__name">
                  <input
                    type="radio"
                    className="ntf-theme-card__radio"
                    name={themeTitleId}
                    value={theme}
                    checked={on}
                    onChange={() => {
                      update({ soundTheme: theme });
                    }}
                  />
                  {name}
                </label>
                <span className="ntf-theme-card__meta">{t("sounds.builtIn")}</span>
                <PlayButton
                  label={t("sounds.previewTheme", { theme: name })}
                  onClick={() => {
                    preview(() => getApi().audioPreviewSoundTheme(theme), "the sound theme");
                  }}
                />
              </div>
            );
          })}
        </div>
      </div>
      <div className="settings-field">
        <label htmlFor={volumeId} className="settings-field__label">
          {volumeLabel}
          <span className="setting-badges">
            <ChangedBadge label={volumeLabel} />
          </span>
        </label>
        <div className="overlay-settings__slider ntf-volume">
          <input
            id={volumeId}
            type="range"
            min={0}
            max={100}
            step={5}
            value={volume}
            aria-valuetext={shown}
            aria-describedby={volumeHintId}
            onChange={(event) => {
              update({ notificationVolume: Number(event.target.value) });
            }}
          />
          <output htmlFor={volumeId}>{shown}</output>
        </div>
        <p id={volumeHintId} className="settings-hint">
          {t("sounds.volumeHint")}
        </p>
      </div>
    </Group>
  );
}

interface EventRowProps {
  event: NotifyEvent;
  choice: EventNotify;
  onChange: (choice: EventNotify) => void;
}

/** One event: Off / Notification / Sound / Both, ▶ preview and "System notification". */
export function EventRow({ event, choice, onChange }: EventRowProps) {
  const { t } = useTranslation("settings");
  const name = useId();
  const labelId = useId();
  const systemId = useId();
  const label = t(`events.label.${event}`);
  const notifies = hasNotification(choice.with);
  return (
    <div className={`ntf-event${choice.with === "off" ? " ntf-event--off" : ""}`}>
      <span className="ntf-event__label">
        <span id={labelId}>{label}</span>
        <span className="setting-badges">
          <ChangedBadge label={label} />
        </span>
      </span>
      <span className="ntf-seg" role="radiogroup" aria-label={label}>
        {choicesOf(event).map((with_) => (
          <label
            key={with_}
            className={`ntf-seg__option${choice.with === with_ ? " ntf-seg__option--on" : ""}`}
          >
            <input
              type="radio"
              className="visually-hidden"
              name={name}
              value={with_}
              checked={choice.with === with_}
              onChange={() => {
                onChange({ ...choice, with: with_ });
              }}
            />
            {t(`events.with.${with_}`)}
          </label>
        ))}
      </span>
      <PlayButton
        label={t("events.preview", { event: label })}
        onClick={() => {
          preview(() => getApi().audioPreviewEventSound(event), "an event sound");
        }}
      />
      <label className={`ntf-system${notifies ? "" : " ntf-system--disabled"}`}>
        <input
          type="checkbox"
          checked={choice.system}
          disabled={!notifies}
          aria-labelledby={`${labelId} ${systemId}`}
          onChange={(change) => {
            onChange({ ...choice, system: change.target.checked });
          }}
        />
        <span id={systemId}>{t("events.system")}</span>
      </label>
    </div>
  );
}

/** Rows for `events` with their choices from the settings; the wizard shows a few of them. */
export function EventRows({
  settings,
  update,
  events,
}: SettingsSectionProps & { events: readonly NotifyEvent[] }) {
  return (
    <>
      {events.map((event) => (
        <EventRow
          key={event}
          event={event}
          choice={settings.events[event]}
          onChange={(choice) => {
            update({ events: { ...settings.events, [event]: choice } });
          }}
        />
      ))}
    </>
  );
}

/** The column titles above the event rows. */
export function EventHead() {
  const { t } = useTranslation("settings");
  return (
    <div className="ntf-event ntf-event--head" aria-hidden="true">
      <span>{t("events.headEvent")}</span>
      <span className="ntf-event__center">{t("events.headWith")}</span>
      <span />
      <span>{t("events.headSystem")}</span>
    </div>
  );
}

/**
 * Events (#1115): one list for sounds and notifications, grouped like the mockup, each event with
 * its own choice.
 */
export function EventsCard({ settings, update }: SettingsSectionProps) {
  const { t } = useTranslation("settings");
  return (
    <Group
      title={t("events.title")}
      icon="bell"
      wide
      actions={
        <button
          type="button"
          className="settings-button"
          onClick={() => {
            update({ events: defaultEvents() });
          }}
        >
          {t("events.reset")}
        </button>
      }
    >
      <p className="settings-hint ntf-events-hint">{t("events.hint")}</p>
      <EventHead />
      {EVENT_GROUPS.map((group) => {
        const title = t(`events.groups.${group.id}`);
        return (
          <div key={group.id} role="group" aria-label={title}>
            <p className="ntf-group">{title}</p>
            <EventRows settings={settings} update={update} events={group.events} />
          </div>
        );
      })}
    </Group>
  );
}
