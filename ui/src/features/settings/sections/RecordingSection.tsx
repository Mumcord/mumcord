import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type RecordingFormat, type RecordingMode } from "../../../api";
import { Select } from "../../../components/Select";
import { useRecordingHotkey } from "../../recording/recordingFormat";
import { RadioGroup } from "../components/RadioGroup";
import { Group } from "../components/Section";
import { Switch } from "../components/Switch";
import { useSettingsNavigation } from "../settingsNavigation";
import type { SettingsSectionProps } from "./types";

const FORMATS: readonly RecordingFormat[] = ["opus", "wav"];
const MODES: readonly RecordingMode[] = ["mixed", "perPerson"];

/** Settings → Recording (FR-26.36, mockup state 4): the defaults for recording calls. */
export function RecordingCard({ settings, update }: SettingsSectionProps) {
  const { t } = useTranslation("settings");
  const navigation = useSettingsNavigation();
  const hotkey = useRecordingHotkey();
  const [folder, setFolder] = useState("");

  useEffect(() => {
    void getApi().recordingFolder().then(setFolder);
  }, [settings.recordingFolder]);

  return (
    <>
      <Group title={t("recording.defaults")} icon="music">
        <RadioGroup
          legend={t("recording.mode.label")}
          value={settings.recordingMode}
          options={MODES.map((m) => ({ value: m, label: t(`recording.mode.${m}`) }))}
          onChange={(recordingMode) => {
            update({ recordingMode });
          }}
        />
        <p className="settings-hint">{t("recording.mode.hint")}</p>
        <div className="settings-control-row">
          <label htmlFor="recording-format">{t("recording.format.label")}</label>
          <Select
            id="recording-format"
            describedBy="recording-format-hint"
            value={settings.recordingFormat}
            options={FORMATS.map((f) => ({ value: f, label: t(`recording.format.${f}`) }))}
            onChange={(value) => {
              update({ recordingFormat: value as RecordingFormat });
            }}
          />
        </div>
        <p id="recording-format-hint" className="settings-hint">
          {t("recording.format.hint")}
        </p>
        <div className="settings-control-row files-save-row">
          <span id="recording-folder-label">{t("recording.folder.label")}</span>
          {/* The folder is text, not a field: only the system picker changes it (as for files). */}
          <span className="files-save-row__path" id="recording-folder" data-tooltip={folder}>
            {folder}
          </span>
          <button
            id="recording-folder-browse"
            type="button"
            className="settings-button"
            aria-labelledby="recording-folder-label recording-folder-browse"
            aria-describedby="recording-folder"
            onClick={() => {
              void getApi()
                .recordingFolderChoose(t("recording.folder.choose"))
                .then((chosen) => {
                  if (chosen !== null) setFolder(chosen);
                });
            }}
          >
            {t("recording.folder.browse")}
          </button>
        </div>
        <Switch
          label={t("recording.ask")}
          description={t("recording.askHint")}
          checked={settings.recordingAskBeforeStart}
          onChange={(recordingAskBeforeStart) => {
            update({ recordingAskBeforeStart });
          }}
        />
      </Group>
      <Group title={t("recording.hotkey")} icon="key">
        <div className="settings-control-row">
          <span>{t("recording.hotkeyAction")}</span>
          <span className="recording-settings__folder">
            <kbd className="settings-kbd">{hotkey ?? t("recording.noHotkey")}</kbd>
            <button
              type="button"
              className="settings-button"
              onClick={() => {
                navigation?.jumpTo({
                  section: "voiceAudio",
                  group: "sections.hotkeys",
                  control: "hotkeys.action.toggleRecording",
                });
              }}
            >
              {t("recording.changeHotkey")}
            </button>
          </span>
        </div>
        <p className="settings-hint">{t("recording.hotkeyHint")}</p>
      </Group>
      <p className="settings-hint">{t("recording.privacy")}</p>
    </>
  );
}
