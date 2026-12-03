import { lazy, useEffect } from "react";
import { useTranslation } from "react-i18next";
import { LiveRegions } from "../a11y";
import { TooltipLayer } from "../components/Tooltip";
import { PersonMenuHost, ProfilePreviewHost } from "../features/members";
import { MovePeopleDialogHost } from "../features/channels/MovePeopleDialog";
import { NotificationsHost } from "../features/notifications";
import { ChatRequestDialogHost, RevokeConsentDialogHost } from "../features/requests";
import { BlockDialogHost } from "../features/blocking";
import { DeleteDialogHost } from "../features/chat";
import { CameraPreviewHost } from "../features/camera/preview";
import { TraySync } from "../features/tray";
import { GlobalHotkeys } from "../features/hotkeys";
import { TipsHost } from "../features/tips";
import { AppShell } from "./AppShell";
import {
  ChannelsMount,
  ChatMount,
  ChatStatusMount,
  MediaWidgetsMount,
  MembersMount,
  ServersMount,
  UserPanelMount,
  WizardMount,
} from "./mounts";
import { useMediaView } from "../features/media/mediaView";
import { PreferencesProvider } from "./PreferencesProvider";
import { SettingsOverlay } from "./SettingsOverlay";
import { setSettingsOpener } from "../features/settings/settingsOpener";
import { useThemePreviewing } from "../theme/themeStore";
import { useDevToolsCapture, useDevToolsUnlocked } from "../features/inspector/devTools";
import { InspectorViewShare } from "../features/inspector/InspectorViewShare";
import { WhatsNewOnStart } from "../features/changelog/WhatsNewOnStart";
import { WindowLookShare } from "../features/licences/WindowLookShare";
import { useServerBrowserOpen } from "../features/serverbrowser";
import { LazyBoundary } from "../components/LazyBoundary";
import { useServerTheme } from "./useServerTheme";
import { useContextActionsListener } from "../features/contextactions";
import { useView } from "./view";
import { ViewProvider } from "./ViewProvider";
import { hideStartScreen } from "./startScreen";

// Opened on demand, so they load as chunks of their own (issue #323).
const WizardRerunOverlay = lazy(() =>
  import("../features/wizard/WizardRerunOverlay").then((m) => ({
    default: m.WizardRerunOverlay,
  })),
);
const ServerBrowser = lazy(() =>
  import("../features/serverbrowser/ServerBrowser").then((m) => ({ default: m.ServerBrowser })),
);
const ServerAdminWindowHost = lazy(() =>
  import("../features/admin").then((m) => ({ default: m.ServerAdminWindowHost })),
);
const PersonActionHost = lazy(() =>
  import("../features/admin").then((m) => ({ default: m.PersonActionHost })),
);
const AdminConfirmHost = lazy(() =>
  import("../features/admin").then((m) => ({ default: m.AdminConfirmHost })),
);

function MainScreen() {
  const { overlay, closeOverlay, openSettings, rerunWizard, closeRerunWizard } = useView();
  // "Manage identities…" and similar links elsewhere in the app land in Settings.
  useEffect(() => {
    setSettingsOpener(openSettings);
    return () => {
      setSettingsOpener(null);
    };
  }, [openSettings]);
  useServerTheme();
  useContextActionsListener();
  useDevToolsCapture();
  const devTools = useDevToolsUnlocked();
  const previewing = useThemePreviewing();
  const browserOpen = useServerBrowserOpen();
  const media = useMediaView();
  return (
    <>
      <AppShell
        inert={overlay !== null && !previewing}
        mediaPanel={media.cinema === "watch" || media.cinema === "share"}
        slots={{
          servers: <ServersMount />,
          channels: <ChannelsMount />,
          userPanel: <UserPanelMount />,
          chatStatus: <ChatStatusMount />,
          chat: <ChatMount />,
          members: <MembersMount />,
          page: browserOpen ? (
            <LazyBoundary>
              <ServerBrowser />
            </LazyBoundary>
          ) : null,
        }}
      />
      {/* Kept mounted under the settings overlay so a watched stream does not restart. */}
      <div inert={overlay !== null && !previewing}>
        <MediaWidgetsMount />
      </div>
      {overlay === "settings" && <SettingsOverlay onClose={closeOverlay} blocked={rerunWizard} />}
      {rerunWizard && (
        <LazyBoundary>
          <WizardRerunOverlay
            onClose={closeRerunWizard}
            onManageIdentities={() => {
              closeRerunWizard();
              openSettings("account");
            }}
          />
        </LazyBoundary>
      )}
      {overlay === null && <ProfilePreviewHost />}
      {overlay === null && <PersonMenuHost />}
      {overlay === null && <MovePeopleDialogHost />}
      {overlay === null && <ChatRequestDialogHost />}
      {overlay === null && <RevokeConsentDialogHost />}
      {overlay === null && <BlockDialogHost />}
      {overlay === null && <DeleteDialogHost />}
      {/* Also above Settings: the camera hotkey may open it from anywhere (FR-8.20). */}
      <CameraPreviewHost />
      {overlay === null && (
        <LazyBoundary>
          <ServerAdminWindowHost />
        </LazyBoundary>
      )}
      {overlay === null && (
        <LazyBoundary>
          <PersonActionHost />
        </LazyBoundary>
      )}
      {overlay === null && (
        <LazyBoundary>
          <AdminConfirmHost />
        </LazyBoundary>
      )}
      {/* Aaron's tips (#637) stay out of the way while the settings are open. */}
      {overlay === null && <TipsHost />}
      <NotificationsHost overlayOpen={overlay !== null} onOpenChat={closeOverlay} />
      <TraySync onOpenSettings={openSettings} />
      <GlobalHotkeys overlayOpen={overlay !== null} />
      {devTools && <InspectorViewShare />}
      <WindowLookShare />
    </>
  );
}

function StartupError() {
  const { t } = useTranslation(["app", "common"]);
  const { retry } = useView();
  return (
    <main className="centered-screen" aria-labelledby="startup-error-title">
      <h1 id="startup-error-title">{t("startupError.title")}</h1>
      <p>{t("startupError.description")}</p>
      <button type="button" className="button button--primary" onClick={retry}>
        {t("common:retry")}
      </button>
    </main>
  );
}

function Screens() {
  const { t } = useTranslation("common");
  const { screen } = useView();

  // The start screen in index.html covers the loading phase and makes way for the first real
  // screen: the main screen, the first-run wizard or the start error.
  useEffect(() => {
    if (screen !== "loading") hideStartScreen();
  }, [screen]);

  switch (screen) {
    case "loading":
      return (
        <main className="centered-screen" aria-busy="true" aria-label={t("appName")}>
          <p role="status">{t("loading")}</p>
        </main>
      );
    case "startupError":
      return <StartupError />;
    case "wizard":
      return (
        <main className="centered-screen wizard-frame" aria-label={t("appName")}>
          <WizardMount />
        </main>
      );
    case "main":
      return <MainScreen />;
  }
}

/**
 * Work for each start once the settings have loaded. Stays mounted from the wizard to the main
 * screen, so it runs once and sees whether this was a first start.
 */
function StartTasks() {
  const { screen } = useView();
  return screen === "wizard" || screen === "main" ? <WhatsNewOnStart /> : null;
}

/** Root component: providers, live regions and the active screen. */
export function App() {
  return (
    <PreferencesProvider>
      <ViewProvider>
        <LiveRegions />
        <StartTasks />
        <Screens />
        <TooltipLayer />
      </ViewProvider>
    </PreferencesProvider>
  );
}
