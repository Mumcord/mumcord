import { useId, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type ReadAloudSettings, type SpeechVoice } from "../../../api";
import { Select } from "../../../components/Select";
import { blocksSwitch, unavailableKey } from "../../readAloud/availability";
import { useReadAloudStatus } from "../../readAloud/readAloudStore";
import { useReadAloudCheck } from "../../readAloud/useReadAloudCheck";
import { useReadAloudOnNotice } from "../../readAloud/useOnNotice";
import "../../readAloud/readAloud.css";
import { Group } from "../components/Section";
import { Switch } from "../components/Switch";
import { useAppInfo } from "../useAppInfo";
import type { SettingsSectionProps } from "./types";

/** Name of a language tag in the UI language, e.g. "English (United States)". */
function languageName(tag: string, uiLanguage: string): string {
  try {
    return new Intl.DisplayNames([uiLanguage], { type: "language" }).of(tag) ?? tag;
  } catch {
    return tag;
  }
}

function primary(tag: string): string {
  return tag.split("-")[0]?.toLowerCase() ?? "";
}

/**
 * "Read aloud" (spec 22 section 5.1): speaks new messages with the system's voices. The card
 * asks the system for its voices when it opens; without a speech service or voice only the
 * disabled switch, the reason and "Check again" are shown (FR-22.47).
 */
export function ReadAloudCard({ settings, update }: SettingsSectionProps) {
  const { t, i18n } = useTranslation("settings");
  const { t: tSpeech } = useTranslation("speech");
  const { voices, screenReader, checking, checkAgain } = useReadAloudCheck();
  const { availability } = useReadAloudStatus();
  const info = useAppInfo();
  const id = useId();
  const showOnNotice = useReadAloudOnNotice();
  const read = settings.readAloud;
  const set = (patch: Partial<ReadAloudSettings>) => {
    update({ readAloud: { ...read, ...patch } });
  };
  const reason = unavailableKey(availability, info?.os);
  const blocked = blocksSwitch(availability);

  return (
    <Group
      title={t("readAloud.title")}
      icon="volume"
      badge={
        <span className="read-aloud__new" aria-hidden="true">
          {t("readAloud.new")}
        </span>
      }
    >
      <p className="settings-hint">{t("readAloud.intro")}</p>
      {screenReader && (
        <p className="settings-hint read-aloud__screen-reader">{t("readAloud.screenReader")}</p>
      )}
      <div className="read-aloud__main">
        <Switch
          label={t("readAloud.switch")}
          checked={read.enabled}
          disabled={blocked}
          {...(reason === null ? {} : { status: t(reason) })}
          onChange={(enabled) => {
            set({ enabled });
            if (enabled) showOnNotice();
          }}
        />
      </div>
      {reason !== null && (
        <button
          type="button"
          className="settings-button read-aloud__check"
          disabled={checking}
          onClick={checkAgain}
        >
          {t("readAloud.checkAgain")}
        </button>
      )}
      {!blocked && (
        <ReadAloudOptions
          id={id}
          read={read}
          set={set}
          voices={voices}
          checked={availability === "available"}
          uiLanguage={i18n.language}
          onTest={() => {
            getApi()
              .readAloudTest(tSpeech("test"))
              .catch((error: unknown) => {
                console.error("Testing read aloud failed", error);
              });
          }}
        />
      )}
    </Group>
  );
}

interface OptionsProps {
  id: string;
  read: ReadAloudSettings;
  set: (patch: Partial<ReadAloudSettings>) => void;
  voices: SpeechVoice[];
  /** The voice list is the system's current one. */
  checked: boolean;
  uiLanguage: string;
  onTest: () => void;
}

function ReadAloudOptions({ id, read, set, voices, checked, uiLanguage, onTest }: OptionsProps) {
  const { t } = useTranslation("settings");
  const voice = voices.find((v) => v.id === read.voice);
  // A stored voice the system no longer has: the default speaks, the choice is kept (FR-22.26).
  const missing = checked && read.voice !== null && voice === undefined;
  const voiceLanguage = voice?.language ?? "";
  const otherLanguage = voiceLanguage !== "" && primary(voiceLanguage) !== primary(uiLanguage);
  const speed = (read.speedPercent / 100).toFixed(1);

  return (
    <>
      <fieldset className="read-aloud__what">
        <legend>{t("readAloud.whatToRead")}</legend>
        <Check
          id={`${id}-channel`}
          label={t("readAloud.channelChat")}
          checked={read.channelChat}
          disabled={read.mentionsOnly}
          onChange={(channelChat) => {
            set({ channelChat });
          }}
        />
        <Check
          id={`${id}-private`}
          label={t("readAloud.privateMessages")}
          checked={read.privateMessages}
          disabled={read.mentionsOnly}
          onChange={(privateMessages) => {
            set({ privateMessages });
          }}
        />
        <Check
          id={`${id}-mentions`}
          label={t("readAloud.mentionsOnly")}
          hint={t("readAloud.mentionsOnlyHint")}
          checked={read.mentionsOnly}
          onChange={(mentionsOnly) => {
            set({ mentionsOnly });
          }}
        />
        <Check
          id={`${id}-joins`}
          label={t("readAloud.joins")}
          checked={read.joins}
          onChange={(joins) => {
            set({ joins });
          }}
        />
        <Check
          id={`${id}-shares`}
          label={t("readAloud.shares")}
          checked={read.shares}
          onChange={(shares) => {
            set({ shares });
          }}
        />
        <Check
          id={`${id}-system`}
          label={t("readAloud.systemMessages")}
          checked={read.systemMessages}
          onChange={(systemMessages) => {
            set({ systemMessages });
          }}
        />
      </fieldset>

      <div className="settings-control-row read-aloud__voice">
        <label htmlFor={`${id}-voice`}>{t("readAloud.voice")}</label>
        <Select
          id={`${id}-voice`}
          describedBy={`${id}-voice-hint`}
          value={voice?.id ?? ""}
          options={[
            { value: "", label: t("readAloud.systemDefault") },
            ...voices.map((v) => ({
              value: v.id,
              label:
                v.language === "" ? v.name : `${v.name} (${languageName(v.language, uiLanguage)})`,
            })),
          ]}
          onChange={(value) => {
            set({ voice: value === "" ? null : value });
          }}
        />
      </div>
      <div id={`${id}-voice-hint`}>
        <p className="settings-hint">{t("readAloud.voiceHint")}</p>
        {missing && <p className="settings-hint">{t("readAloud.voiceMissing")}</p>}
        {otherLanguage && (
          <p className="settings-hint">
            {t("readAloud.voiceLanguage", {
              language: languageName(voiceLanguage, uiLanguage),
            })}
          </p>
        )}
      </div>

      <Slider
        id={`${id}-speed`}
        label={t("readAloud.speed")}
        min={50}
        max={200}
        step={10}
        value={read.speedPercent}
        shown={t("readAloud.speedValue", { speed })}
        spoken={t("readAloud.speedValueSpoken", { speed })}
        onChange={(speedPercent) => {
          set({ speedPercent });
        }}
      />
      <Slider
        id={`${id}-volume`}
        label={t("readAloud.volume")}
        min={0}
        max={100}
        step={5}
        value={read.volumePercent}
        shown={t("readAloud.volumeValue", { percent: read.volumePercent })}
        spoken={t("readAloud.volumeValueSpoken", { percent: read.volumePercent })}
        onChange={(volumePercent) => {
          set({ volumePercent });
        }}
      />

      <Check
        id={`${id}-name`}
        label={t("readAloud.senderName")}
        hint={t("readAloud.senderNameHint")}
        checked={read.senderName}
        onChange={(senderName) => {
          set({ senderName });
        }}
      />
      <Check
        id={`${id}-shorten`}
        label={t("readAloud.shortenLong")}
        hint={t("readAloud.shortenLongHint")}
        checked={read.shortenLong}
        onChange={(shortenLong) => {
          set({ shortenLong });
        }}
      />

      <div className="settings-control-row read-aloud__test">
        <div className="settings-control-row__label">
          <span id={`${id}-try`}>{t("readAloud.tryIt")}</span>
          <p className="settings-hint" id={`${id}-try-hint`}>
            {t("readAloud.tryItHint")}
          </p>
        </div>
        <button
          type="button"
          className="settings-button"
          aria-describedby={`${id}-try-hint`}
          onClick={onTest}
        >
          <span aria-hidden="true">▶ </span>
          {t("readAloud.test")}
        </button>
      </div>

      <p className="settings-hint">{t("readAloud.footnote")}</p>
    </>
  );
}

function Check({
  id,
  label,
  hint,
  checked,
  disabled = false,
  onChange,
}: {
  id: string;
  label: string;
  hint?: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}): ReactNode {
  return (
    <div className="read-aloud__check-row">
      <input
        id={id}
        type="checkbox"
        checked={checked}
        disabled={disabled}
        aria-describedby={hint === undefined ? undefined : `${id}-hint`}
        onChange={(event) => {
          onChange(event.target.checked);
        }}
      />
      <div>
        <label htmlFor={id}>{label}</label>
        {hint !== undefined && (
          <p className="settings-hint" id={`${id}-hint`}>
            {hint}
          </p>
        )}
      </div>
    </div>
  );
}

function Slider({
  id,
  label,
  min,
  max,
  step,
  value,
  shown,
  spoken,
  onChange,
}: {
  id: string;
  label: string;
  min: number;
  max: number;
  step: number;
  value: number;
  shown: string;
  spoken: string;
  onChange: (value: number) => void;
}): ReactNode {
  return (
    <div className="settings-control-row read-aloud__slider">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        aria-valuetext={spoken}
        onChange={(event) => {
          onChange(Number(event.target.value));
        }}
      />
      <output htmlFor={id}>{shown}</output>
    </div>
  );
}
