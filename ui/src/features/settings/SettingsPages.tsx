import { useTranslation } from "react-i18next";
import { SettingsImport } from "../mumbleImport/SettingsImport";
import { MumblePluginsGroup } from "../mumblePlugins";
import { WhisperTargetsGroup } from "../whisper/WhisperTargetsGroup";
import {
  LicencesCard,
  SetupCard,
  SupportCard,
  TipsCard,
  VersionCard,
} from "./sections/AboutSection";
import { AccessibilityCard } from "./sections/AccessibilitySection";
import { AcceptedConversationsGroup } from "./sections/AcceptedConversationsGroup";
import { ChannelListCard, LookCard, StartupCard, ThemeCard } from "./sections/AppearanceSection";
import { MicrophoneCard, SpeakersCard } from "./sections/AudioSection";
import { BlockedMessagesGroup, BlockedUsersGroup } from "./sections/BlockedUsersGroup";
import { BetaFeaturesCard } from "./sections/BetaFeaturesCard";
import { CacheGroup } from "./sections/CacheGroup";
import { DiskWritesGroup } from "./sections/DiskWritesGroup";
import {
  ExternalContentCard,
  HistorySyncCard,
  MessageHistoryCard,
  PerServerHistoryCard,
} from "./sections/ChatHistorySection";
import { DefaultAvatarGroup } from "./sections/DefaultAvatarGroup";
import { CrashReportsCard } from "./crash/CrashReportsCard";
import { DiagnosticsCard } from "./sections/DiagnosticsSection";
import { DndGroup } from "./sections/DndGroup";
import { DuckingGroup } from "./sections/DuckingGroup";
import { OtherAppsGroup } from "./sections/OtherAppsGroup";
import { ListenDuckingGroup } from "./sections/ListenDuckingGroup";
import { GamePluginsGroup } from "./sections/GamePluginsGroup";
import { IdentitiesCard } from "./sections/IdentitySection";
import { LanguageCard } from "./sections/LanguageSection";
import { LocalMutesGroup } from "./sections/LocalMutesGroup";
import { NowGamingGroup } from "./sections/NowGamingGroup";
import { NowPlayingGroup } from "./sections/NowPlayingGroup";
import { InGameOverlayCard } from "./sections/OverlaySection";
import { DeveloperToolsCard } from "./sections/PacketInspectorSection";
import { PositionalGroup } from "./sections/PositionalGroup";
import { FileSharingSettings } from "../files/FileSharingSettings";
import { ActivityHistoryCard } from "./sections/ActivityHistoryCard";
import { ConnectionsCard } from "./sections/PrivacySection";
import { HelpImproveCard } from "./sections/HelpImproveCard";
import { PrivacySummaryCard } from "./sections/PrivacySummaryCard";
import { PrivateMessagesGroup } from "./sections/PrivateMessagesGroup";
import { CodecCard, HardwareCard, QualityDefaultsCard } from "./sections/ScreenSharingSection";
import { RecordingCard } from "./sections/RecordingSection";
import { BackgroundCard, CameraCard, CameraPrivacyCard, OthersCamerasCard } from "./camera";
import { ServerConnectionsCard } from "./sections/ServersSection";
import { EventsCard, SoundsCard } from "./sections/NotificationsSection";
import { SoundPacksProvider } from "./sections/sounds/SoundPacksProvider";
import { ReadAloudCard } from "./sections/ReadAloudCard";
import type { SettingsSectionProps } from "./sections/types";
import { UpdatesCard } from "./sections/UpdatesSection";
import { DeveloperModeCard, PluginsSection } from "../plugins";
import { HotkeysCard } from "./sections/HotkeysSection";
import { RemoteControlCard } from "./sections/RemoteControlCard";
import {
  ConnectingCard,
  TalkModeCard,
  VoiceQualityCard,
  VoiceSoundCard,
} from "./sections/VoiceSection";
import { AdvancedFold } from "./components/AdvancedFold";
import type { SectionId } from "./sectionIds";
import type { PresetId } from "../wizard/presets";

interface SettingsPageProps extends SettingsSectionProps {
  id: SectionId;
  /** macOS has no in-game overlay (QA.58). */
  macos: boolean;
  /** The developer tools card stays hidden until they are unlocked (issue #60). */
  devTools: boolean;
  /** The preset all preset-covered values match right now, for the privacy summary. */
  presetMatch: PresetId | null;
}

/** The section cards of one settings group (#161); keep `settingsIndex` in step. */
export function SettingsPageCards({
  id,
  settings,
  update,
  macos,
  devTools,
  presetMatch,
}: SettingsPageProps) {
  const { t } = useTranslation("settings");
  const props = { settings, update };
  switch (id) {
    case "general":
      return (
        <>
          <StartupCard {...props} />
          <LanguageCard {...props} />
          <UpdatesCard {...props} />
          <AccessibilityCard {...props} />
        </>
      );
    case "account":
      return (
        <>
          <IdentitiesCard />
          <DefaultAvatarGroup {...props} />
        </>
      );
    case "microphone":
      return (
        <>
          <MicrophoneCard {...props} />
          <TalkModeCard {...props} />
          <VoiceSoundCard {...props} />
          <WhisperTargetsGroup />
          <AdvancedFold summary={t("advancedFold.microphone")}>
            <ConnectingCard {...props} />
            <RemoteControlCard {...props} />
            <HotkeysCard {...props} />
          </AdvancedFold>
        </>
      );
    case "audio":
      return (
        <>
          <SpeakersCard {...props} />
          <VoiceQualityCard {...props} />
          <OtherAppsGroup {...props} />
          <PositionalGroup {...props} />
          <AdvancedFold summary={t("advancedFold.audio")}>
            <DuckingGroup {...props} />
            <ListenDuckingGroup {...props} />
          </AdvancedFold>
        </>
      );
    case "chat":
      return (
        <>
          <PrivateMessagesGroup {...props} />
          <LocalMutesGroup {...props} />
          <BlockedUsersGroup />
          <BlockedMessagesGroup {...props} />
          <AcceptedConversationsGroup />
          <MessageHistoryCard {...props} />
          <ReadAloudCard {...props} />
        </>
      );
    case "notifications":
      return (
        <SoundPacksProvider>
          <SoundsCard {...props} />
          <DndGroup />
          <EventsCard {...props} />
        </SoundPacksProvider>
      );
    case "sharing":
      return (
        <>
          {/* The small cards share one cell so File sharing beside them is not stretched. */}
          <div className="settings-stack">
            <NowPlayingGroup {...props} />
            <NowGamingGroup {...props} />
            <HistorySyncCard {...props} />
          </div>
          <FileSharingSettings {...props} />
          <ExternalContentCard {...props} />
        </>
      );
    case "privacy":
      return (
        <>
          <PrivacySummaryCard settings={settings} presetMatch={presetMatch} />
          <HelpImproveCard {...props} />
          <ConnectionsCard {...props} />
          <ActivityHistoryCard {...props} />
        </>
      );
    case "plugins":
      return (
        <>
          <PluginsSection
            developerMode={settings.developerMode}
            mirror={{
              url: settings.pluginsMirrorUrl,
              onChange: (pluginsMirrorUrl) => {
                update({ pluginsMirrorUrl });
              },
            }}
            updateMode={settings.pluginsUpdates}
            onUpdateModeChange={(pluginsUpdates) => {
              update({ pluginsUpdates });
            }}
          />
          <MumblePluginsGroup
            allowed={settings.mumblePluginsAllowed}
            onAllowedChange={(mumblePluginsAllowed) => {
              update({ mumblePluginsAllowed });
            }}
          />
        </>
      );
    case "screenSharing":
      return (
        <>
          <QualityDefaultsCard {...props} />
          <CodecCard {...props} />
          <HardwareCard {...props} />
        </>
      );
    case "recording":
      return <RecordingCard {...props} />;
    case "camera":
      return (
        <>
          <CameraCard {...props} />
          <BackgroundCard {...props} />
          <CameraPrivacyCard {...props} />
          <OthersCamerasCard {...props} />
        </>
      );
    case "appearance":
      return (
        <>
          <ThemeCard {...props} />
          <LookCard {...props} />
          <ChannelListCard {...props} />
        </>
      );
    case "servers":
      return (
        <>
          <ServerConnectionsCard {...props} />
          <SettingsImport {...props} />
          <PerServerHistoryCard />
        </>
      );
    case "gaming":
      return (
        <>
          {!macos && <InGameOverlayCard />}
          <GamePluginsGroup />
        </>
      );
    case "advanced":
      return (
        <>
          <BetaFeaturesCard {...props} />
          <DeveloperModeCard {...props} />
          {devTools && <DeveloperToolsCard />}
          <CrashReportsCard />
          <DiagnosticsCard {...props} />
          <CacheGroup />
          <DiskWritesGroup {...props} />
          <LicencesCard />
        </>
      );
    case "about":
      return (
        <>
          <VersionCard {...props} />
          <SupportCard />
          <SetupCard />
          <TipsCard />
        </>
      );
  }
}
