import { useId, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type EventNotify, type NotifyEvent } from "../../../api";
import {
  choicesOf,
  defaultEvents,
  EVENT_GROUPS,
  hasNotification,
} from "../../notifications/events";
import { Group } from "../components/Section";
import { ChangedBadge } from "../components/SettingBadges";
import { CustomBadge, EventSoundMenu, SoundSourceNote } from "./sounds/EventSound";
import { PlayButton } from "./sounds/PlayButton";
import { preview, useSoundPacks } from "./sounds/soundPacks";
import { sourceOf } from "./sounds/soundSources";
import { useSoundReplace } from "./sounds/useSoundReplace";
import type { SettingsSectionProps } from "./types";
import "./notifications.css";
import "./sounds/sounds.css";

export { SoundsCard } from "./sounds/SoundsCard";

interface EventRowProps {
  event: NotifyEvent;
  choice: EventNotify;
  onChange: (choice: EventNotify) => void;
  /** Where the sound comes from, under the label (Settings only, not the wizard). */
  source?: ReactNode;
  /** Marks an own sound with "Custom". */
  custom?: boolean;
  /** The ⋯ menu after the ▶ preview. */
  menu?: ReactNode;
}

/** One event: Off / Notification / Sound / Both, ▶ preview and "System notification". */
export function EventRow({ event, choice, onChange, source, custom = false, menu }: EventRowProps) {
  const { t } = useTranslation("settings");
  const name = useId();
  const labelId = useId();
  const systemId = useId();
  const label = t(`events.label.${event}`);
  const notifies = hasNotification(choice.with);
  return (
    <div
      className={`ntf-event${choice.with === "off" ? " ntf-event--off" : ""}${menu === undefined ? "" : " ntf-event--menu"}`}
    >
      <span className="ntf-event__text">
        <span className="ntf-event__label">
          <span id={labelId}>{label}</span>
          {custom && <CustomBadge />}
          <span className="setting-badges">
            <ChangedBadge label={label} />
          </span>
        </span>
        {source}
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
      {menu}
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

/** The column titles above the event rows; `withMenu` leaves room for the ⋯ column. */
export function EventHead({ withMenu = false }: { withMenu?: boolean }) {
  const { t } = useTranslation("settings");
  return (
    <div
      className={`ntf-event ntf-event--head${withMenu ? " ntf-event--menu" : ""}`}
      aria-hidden="true"
    >
      <span>{withMenu ? t("sounds.headEventSound") : t("events.headEvent")}</span>
      <span className="ntf-event__center">{t("events.headWith")}</span>
      <span />
      {withMenu && <span />}
      <span>{t("events.headSystem")}</span>
    </div>
  );
}

/** An event row of Settings with where its sound comes from and its ⋯ menu (FR-1.27b). */
function SettingsEventRow({
  settings,
  update,
  event,
  onReplace,
  onReset,
}: SettingsSectionProps & {
  event: NotifyEvent;
  onReplace: (event: NotifyEvent) => void;
  onReset: (event: NotifyEvent) => void;
}) {
  const { t } = useTranslation("settings");
  const { packs } = useSoundPacks();
  const source = sourceOf(event, settings, packs);
  const custom = source.kind === "custom";
  // What plays again once the own sound is reset.
  const resetTo = custom
    ? sourceOf(
        event,
        { ...settings, customSounds: settings.customSounds.filter((own) => own.event !== event) },
        packs,
      )
    : null;
  return (
    <EventRow
      event={event}
      choice={settings.events[event]}
      onChange={(choice) => {
        update({ events: { ...settings.events, [event]: choice } });
      }}
      source={<SoundSourceNote source={source} />}
      custom={custom}
      menu={
        <EventSoundMenu
          label={t(`events.label.${event}`)}
          resetTo={resetTo}
          onReplace={() => {
            onReplace(event);
          }}
          onReset={() => {
            onReset(event);
          }}
        />
      }
    />
  );
}

/**
 * Events (#1115): one list for sounds and notifications, grouped like the mockup, each event with
 * its own choice, the source of its sound and "Replace sound" (FR-1.27b).
 */
export function EventsCard({ settings, update }: SettingsSectionProps) {
  const { t } = useTranslation("settings");
  const sounds = useSoundReplace(update);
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
      {sounds.failure !== null && (
        <p className="settings-error" role="alert">
          {sounds.failure}
        </p>
      )}
      <EventHead withMenu />
      {EVENT_GROUPS.map((group) => {
        const title = t(`events.groups.${group.id}`);
        return (
          <div key={group.id} role="group" aria-label={title}>
            <p className="ntf-group">{title}</p>
            {group.events.map((event) => (
              <SettingsEventRow
                key={event}
                settings={settings}
                update={update}
                event={event}
                onReplace={sounds.replace}
                onReset={sounds.reset}
              />
            ))}
          </div>
        );
      })}
      {sounds.dialog}
    </Group>
  );
}
