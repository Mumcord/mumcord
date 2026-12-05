import { useEffect, useId, useRef, useState, type RefObject, type SubmitEvent } from "react";
import { useTranslation } from "react-i18next";
import { getApi } from "../../../api";
import type { OtherAppsAvailability, RunningApp } from "../../../bindings/commands";
import { sameApp } from "../../otherApps/talkers";
import { Group } from "../components/Section";
import { SettingsIcon } from "../components/SettingsIcon";
import { Switch } from "../components/Switch";
import { useAppInfo } from "../useAppInfo";
import { DUCKING_MAX_PERCENT, DUCKING_MIN_PERCENT } from "./DuckingGroup";
import type { SettingsSectionProps } from "./types";
import "./otherApps.css";

/** How often the "Running now" list is refreshed while it is open (spec 28 section 5.2). */
const RUNNING_REFRESH_MS = 3000;

/**
 * "Other applications" (spec 28): lower music, games and other programs while people in the
 * voice channel talk, how far, also for the own voice, and which apps never. Where the system
 * cannot do it, the card says why and its controls are disabled (FR-28.20).
 */
export function OtherAppsGroup(props: SettingsSectionProps) {
  const [managing, setManaging] = useState(false);
  const manageRef = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef(false);
  const availability = useAvailability();
  useEffect(() => {
    if (!managing && returnFocus.current) {
      returnFocus.current = false;
      manageRef.current?.focus();
    }
  }, [managing]);
  if (managing) {
    return (
      <Exclusions
        {...props}
        onDone={() => {
          returnFocus.current = true;
          setManaging(false);
        }}
      />
    );
  }
  return (
    <Overview
      {...props}
      availability={availability}
      manageRef={manageRef}
      onManage={() => {
        setManaging(true);
      }}
    />
  );
}

function useAvailability(): OtherAppsAvailability | null {
  const [availability, setAvailability] = useState<OtherAppsAvailability | null>(null);
  useEffect(() => {
    let active = true;
    getApi()
      .otherAppsAvailability()
      .then(
        (loaded) => {
          if (active) setAvailability(loaded);
        },
        (error: unknown) => {
          console.error("Checking whether other apps can be lowered failed", error);
        },
      );
    return () => {
      active = false;
    };
  }, []);
  return availability;
}

function Overview({
  settings,
  update,
  availability,
  manageRef,
  onManage,
}: SettingsSectionProps & {
  availability: OtherAppsAvailability | null;
  manageRef: RefObject<HTMLButtonElement | null>;
  onManage: () => void;
}) {
  const { t } = useTranslation("settings");
  const id = useId();
  const os = (useAppInfo()?.os ?? "").toLowerCase();
  const unavailable = availability !== null && availability !== "available";
  const on = settings.otherAppsDucking;
  const shown = t("audio.duckingLevelValue", { percent: settings.otherAppsDuckingPercent });
  const count = settings.otherAppsDuckingExclusions.length;
  const note = noteKeys(availability, os);
  return (
    <Group
      title={t("otherApps.title")}
      icon="volume"
      badge={
        unavailable ? (
          <span className="setting-badge other-apps__badge">{t("otherApps.notAvailable")}</span>
        ) : undefined
      }
    >
      <Switch
        label={t("otherApps.lower")}
        description={t("otherApps.lowerHint")}
        checked={on}
        disabled={unavailable}
        onChange={(otherAppsDucking) => {
          update({ otherAppsDucking });
        }}
      />
      <div className="settings-field overlay-settings__slider">
        <label htmlFor={id}>{t("otherApps.level")}</label>
        <input
          id={id}
          type="range"
          min={DUCKING_MIN_PERCENT}
          max={DUCKING_MAX_PERCENT}
          step={5}
          value={settings.otherAppsDuckingPercent}
          disabled={!on || unavailable}
          aria-valuetext={shown}
          onChange={(event) => {
            update({ otherAppsDuckingPercent: Number(event.target.value) });
          }}
        />
        <output htmlFor={id}>{shown}</output>
      </div>
      <Switch
        label={t("otherApps.alsoSelf")}
        {...(unavailable ? {} : { description: t("otherApps.alsoSelfHint") })}
        checked={settings.otherAppsDuckingSelf}
        disabled={!on || unavailable}
        onChange={(otherAppsDuckingSelf) => {
          update({ otherAppsDuckingSelf });
        }}
      />
      {!unavailable && (
        <div className="settings-control-row">
          <div className="settings-control-row__label">
            <span>{t("otherApps.never")}</span>
            <p className="settings-hint">{t("otherApps.neverHint")}</p>
          </div>
          <button
            ref={manageRef}
            type="button"
            className="settings-button other-apps__manage"
            onClick={onManage}
          >
            {count > 0 ? t("otherApps.manageCount", { count }) : t("otherApps.manage")}
          </button>
        </div>
      )}
      {note !== null && (
        <p
          className={
            unavailable ? "other-apps__note other-apps__note--warning" : "other-apps__note"
          }
        >
          <SettingsIcon name="info" />
          <span>
            <strong>{t(note.lead)}</strong> {t(note.text)}
          </span>
        </p>
      )}
    </Group>
  );
}

type NoteKey =
  | "otherApps.linuxLead"
  | "otherApps.linuxNote"
  | "otherApps.windowsLead"
  | "otherApps.windowsNote"
  | "otherApps.macosLead"
  | "otherApps.macosNote"
  | "otherApps.freebsdLead"
  | "otherApps.freebsdNote"
  | "otherApps.noServerLead"
  | "otherApps.noServerNote";

/** The platform note under the card (spec 28 sections 5.1 and 5.3). */
function noteKeys(
  availability: OtherAppsAvailability | null,
  os: string,
): { lead: NoteKey; text: NoteKey } | null {
  switch (availability) {
    case null:
      return null;
    case "noSoundServer":
      return { lead: "otherApps.noServerLead", text: "otherApps.noServerNote" };
    case "notOnThisSystem":
      return os.startsWith("freebsd")
        ? { lead: "otherApps.freebsdLead", text: "otherApps.freebsdNote" }
        : { lead: "otherApps.macosLead", text: "otherApps.macosNote" };
    case "available":
      return os.startsWith("windows")
        ? { lead: "otherApps.windowsLead", text: "otherApps.windowsNote" }
        : { lead: "otherApps.linuxLead", text: "otherApps.linuxNote" };
  }
}

/** The apps with sound right now, refreshed while the list is open. */
function useRunningApps(): RunningApp[] {
  const [apps, setApps] = useState<RunningApp[]>([]);
  useEffect(() => {
    let active = true;
    const load = () => {
      getApi()
        .otherAppsRunning()
        .then(
          (loaded) => {
            if (active) setApps(loaded);
          },
          (error: unknown) => {
            console.warn("Listing the apps with sound failed", error);
          },
        );
    };
    load();
    const timer = window.setInterval(load, RUNNING_REFRESH_MS);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);
  return apps;
}

function matches(app: RunningApp, name: string): boolean {
  return sameApp(app.name, name) || sameApp(app.program, name);
}

/** "Never lower these apps" (mockup state 2): the list, the apps with sound, add by name. */
function Exclusions({ settings, update, onDone }: SettingsSectionProps & { onDone: () => void }) {
  const { t } = useTranslation("settings");
  const inputId = useId();
  const doneRef = useRef<HTMLButtonElement>(null);
  const [typed, setTyped] = useState("");
  const running = useRunningApps();
  const excluded = settings.otherAppsDuckingExclusions;
  const candidates = running.filter((app) => !excluded.some((name) => matches(app, name)));
  useEffect(() => {
    doneRef.current?.focus();
  }, []);
  const set = (otherAppsDuckingExclusions: string[]) => {
    update({ otherAppsDuckingExclusions });
  };
  const add = (name: string) => {
    const trimmed = name.trim();
    if (trimmed === "" || excluded.some((entry) => sameApp(entry, trimmed))) return;
    set([...excluded, trimmed]);
  };
  const onSubmit = (event: SubmitEvent) => {
    event.preventDefault();
    add(typed);
    setTyped("");
  };
  return (
    <Group
      title={t("otherApps.never")}
      icon="volume"
      actions={
        <button ref={doneRef} type="button" className="settings-button" onClick={onDone}>
          {t("otherApps.done")}
        </button>
      }
    >
      <p className="settings-hint">{t("otherApps.neverIntro")}</p>
      <h4 className="other-apps__heading">{t("otherApps.neverLowered", { n: excluded.length })}</h4>
      {excluded.length === 0 ? (
        <p className="settings-hint">{t("otherApps.neverEmpty")}</p>
      ) : (
        <ul className="other-apps__list">
          {excluded.map((name) => (
            <AppRow
              key={name}
              name={name}
              playing={running.some((app) => app.playing && matches(app, name))}
              action={t("otherApps.remove")}
              actionLabel={t("otherApps.removeApp", { name })}
              danger
              onAction={() => {
                set(excluded.filter((entry) => entry !== name));
              }}
            />
          ))}
        </ul>
      )}
      <h4 className="other-apps__heading">{t("otherApps.runningNow")}</h4>
      {candidates.length === 0 ? (
        <p className="settings-hint">{t("otherApps.noneRunning")}</p>
      ) : (
        <ul className="other-apps__list">
          {candidates.map((app) => (
            <AppRow
              key={app.name}
              name={app.name}
              playing={app.playing}
              action={t("otherApps.add")}
              actionLabel={t("otherApps.addApp", { name: app.name })}
              onAction={() => {
                add(app.name);
              }}
            />
          ))}
        </ul>
      )}
      <h4 className="other-apps__heading">
        <label htmlFor={inputId}>{t("otherApps.addByName")}</label>
      </h4>
      <form className="other-apps__add" onSubmit={onSubmit}>
        <input
          id={inputId}
          className="settings-input"
          value={typed}
          maxLength={100}
          placeholder={t("otherApps.addPlaceholder")}
          onChange={(event) => {
            setTyped(event.target.value);
          }}
        />
        <button type="submit" className="settings-button" disabled={typed.trim() === ""}>
          {t("otherApps.add")}
        </button>
      </form>
      <p className="settings-hint">{t("otherApps.addHint")}</p>
    </Group>
  );
}

function AppRow({
  name,
  playing,
  action,
  actionLabel,
  danger = false,
  onAction,
}: {
  name: string;
  playing: boolean;
  action: string;
  actionLabel: string;
  danger?: boolean;
  onAction: () => void;
}) {
  const { t } = useTranslation("settings");
  return (
    <li className="other-apps__row">
      <span
        className="other-apps__avatar"
        style={{ backgroundColor: avatarColor(name) }}
        aria-hidden="true"
      >
        {name.trim().charAt(0).toUpperCase()}
      </span>
      <span className="other-apps__name">{name}</span>
      {playing && <span className="other-apps__playing">{t("otherApps.playing")}</span>}
      <button
        type="button"
        className={danger ? "settings-button other-apps__remove" : "settings-button"}
        aria-label={actionLabel}
        onClick={onAction}
      >
        {action}
      </button>
    </li>
  );
}

/** A stable colour per name, dark enough for white letters in both themes. */
function avatarColor(name: string): string {
  let hash = 0;
  for (const char of name.toLowerCase()) hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
  return `hsl(${String(hash % 360)} 60% 38%)`;
}
