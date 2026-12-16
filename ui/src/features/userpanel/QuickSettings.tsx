/**
 * Quick-settings menu on the settings (gear) button: the few switches people flip often, applied
 * and saved right away like in the full settings (FR-1.66, QA.47). Same look and keys as the
 * other context menus. Rows are grouped and one line high; every explanation sits behind a "?"
 * button (#234).
 */
import {
  Children,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { getApi, type PmRule, type TalkMode, type Theme } from "../../api";
import { InfoTip } from "../../components/InfoTip";
import { dndSource, useDnd } from "../dnd/useDnd";
import { useSettings } from "../settings/useSettings";
import { useReadAloudOnNotice } from "../readAloud/useOnNotice";
import { useReadAloudRow } from "../readAloud/useReadAloudRow";
import { openPositionalViewer } from "../positional/viewerStore";
import { openSettingsAt, openSettingsSection } from "../settings/settingsOpener";
import "./quicksettings.css";

/** Gap kept between the menu and the window edge. */
const EDGE = 8;

/** One menu row; the "?" buttons in a row are reached with the horizontal arrows. */
const ROW = ".quick-settings__row";
const ITEM = '[role="menuitemcheckbox"], [role="menuitemradio"], [role="menuitem"]';
const TIP = "button.info-tip";

const THEMES: readonly Theme[] = ["system", "dark", "light"];

const PM_RULES: readonly PmRule[] = ["everyone", "friendsOnly", "nobody"];

const TALK_MODES: readonly TalkMode[] = ["voiceActivation", "pushToTalk", "continuous"];

const ICON = {
  link: "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1",
  file: "M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9zM14 3v6h6",
  history: "M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5M12 7v5l3 2",
  share:
    "M18 2a3 3 0 1 0 0 6a3 3 0 1 0 0-6M6 9a3 3 0 1 0 0 6a3 3 0 1 0 0-6M18 16a3 3 0 1 0 0 6a3 3 0 1 0 0-6M8.6 13.5l6.8 4M15.4 6.5l-6.8 4",
  music: "M9 18V5l12-2v13M9 18a3 3 0 1 1-6 0a3 3 0 1 1 6 0M21 16a3 3 0 1 1-6 0a3 3 0 1 1 6 0",
  game: "M6 11h4M8 9v4M15 12h.01M18 10h.01M17.3 5H6.7a4 4 0 0 0-3.9 3.2l-1.5 7A2.5 2.5 0 0 0 5.9 17l1.4-2h9.4l1.4 2a2.5 2.5 0 0 0 4.6-1.8l-1.5-7A4 4 0 0 0 17.3 5z",
  system: "M3 5h18v11H3zM8 20h8M12 16v4",
  dark: "M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z",
  speech: "M11 5 6 9H2v6h4l5 4V5zM15.5 8.5a5 5 0 0 1 0 7M19 5a10 10 0 0 1 0 14",
  light:
    "M12 8a4 4 0 1 0 0 8a4 4 0 0 0 0-8zM12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4",
  settings: "M5 12h14M13 6l6 6l-6 6",
  profile: "M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2M12 3a4 4 0 1 0 0 8a4 4 0 0 0 0-8z",
  register: "M12 2l8 3v6c0 5-3.5 9-8 11c-4.5-2-8-6-8-11V5zM9 12l2 2l4-4",
  positional: "M3 18v-6a9 9 0 0 1 18 0v6M3 18a2 2 0 0 0 2 2h1v-6H3M21 18a2 2 0 0 1-2 2h-1v-6h3",
  radar: "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8M12 12l5-7",
  chevron: "M9 6l6 6l-6 6",
  image: "M3 5h18v14H3zM3 16l5-5l4 4l3-3l6 6M9 9.5a1 1 0 1 0 0 .01",
  lowLatency: "M13 2L3 14h9l-1 8l10-12h-9l1-8z",
  plugin: "M9 3v4M15 3v4M7 7h10v5a5 5 0 0 1-10 0zM12 17v4",
} as const;

function Glyph({ d }: { d: string }) {
  return (
    <svg
      className="quick-settings__glyph"
      viewBox="0 0 24 24"
      width="18"
      height="18"
      aria-hidden="true"
      focusable="false"
    >
      <path
        d={d}
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

/** A named block of rows, so screen readers hear which group a row belongs to. */
function Section({ title, children }: { title: string; children: ReactNode }) {
  const id = useId();
  return (
    <div className="quick-settings__section" role="group" aria-labelledby={id}>
      <div id={id} className="quick-settings__group-title">
        {title}
      </div>
      {children}
    </div>
  );
}

/**
 * A group that opens and closes in place (Sharing, Beta), with the number of its rows next to the
 * name so a closed group does not look empty. The count follows the rows passed in.
 */
function CollapsibleGroup({
  label,
  open,
  onToggle,
  link,
  children,
}: {
  label: string;
  open: boolean;
  onToggle: () => void;
  /** A row after the settings that opens their page; it is not a setting, so it is not counted. */
  link?: ReactNode;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <>
      <button
        type="button"
        role="menuitem"
        aria-expanded={open}
        aria-controls={id}
        tabIndex={-1}
        className="quick-settings__row quick-settings__group"
        onClick={onToggle}
      >
        <span className="quick-settings__chevron" aria-hidden="true">
          <Glyph d={ICON.chevron} />
        </span>
        <span className="quick-settings__label">{label}</span>
        <span className="quick-settings__count" aria-hidden="true">
          {Children.toArray(children).length}
        </span>
      </button>
      {open && (
        <div id={id} role="group" aria-label={label}>
          <div className="quick-settings__nested">
            {children}
            {link}
          </div>
        </div>
      )}
    </>
  );
}

export interface QuickSettingsState {
  /** Viewport position of the pointer (or of the button for keyboard use). */
  x: number;
  y: number;
  /** Gets the focus back when the menu closes. */
  opener: HTMLElement | null;
}

/** What the account rows need to know about the own user on the connected server. */
export interface QuickSettingsAccount {
  connected: boolean;
  registered: boolean;
  /** The server lets the own, not yet registered user register. */
  canRegister: boolean;
  onEditProfile: () => void;
  onRegister: () => void;
}

interface Choice {
  value: string;
  label: string;
  checked: boolean;
  /** SVG path drawn before the label, e.g. the three theme modes. */
  icon?: string;
  testId?: string;
  onSelect: () => void;
}

export function QuickSettings({
  menu,
  account,
  onClose,
  onOpenSettings,
}: {
  menu: QuickSettingsState;
  account: QuickSettingsAccount;
  onClose: () => void;
  onOpenSettings: () => void;
}) {
  const { t } = useTranslation("userpanel");
  // The "About …" wording of the shared "?" buttons is translated once, in the connection bundle.
  const { t: tc } = useTranslation("connection");
  const { settings, update } = useSettings();
  const dnd = useDnd();
  const readAloud = useReadAloudRow(settings);
  const showReadAloudOnNotice = useReadAloudOnNotice();
  const [supported, setSupported] = useState(true);
  const [gamingSupported, setGamingSupported] = useState(true);
  // The collapsible groups start closed on every open; the state lives only while the menu is open.
  const [sharingOpen, setSharingOpen] = useState(false);
  const [betaOpen, setBetaOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const ready = settings !== null && dnd.state !== null;

  const close = (returnFocus: boolean) => {
    onClose();
    if (returnFocus && menu.opener?.isConnected) menu.opener.focus();
  };

  const about = (topic: string) => tc("about", { label: topic });

  useEffect(() => {
    let active = true;
    getApi()
      .nowPlayingStatus()
      .then(
        (status) => {
          if (active) setSupported(status.supported);
        },
        (error: unknown) => {
          console.error("Reading the now-playing status failed", error);
        },
      );
    getApi()
      .nowGamingStatus()
      .then(
        (status) => {
          if (active) setGamingSupported(status.supported);
        },
        (error: unknown) => {
          console.error("Reading the now-gaming status failed", error);
        },
      );
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    const dismiss = () => {
      onClose();
    };
    const onPointerDown = (event: PointerEvent) => {
      if (!(event.target instanceof Node && ref.current?.contains(event.target))) dismiss();
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("blur", dismiss);
    window.addEventListener("resize", dismiss);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("blur", dismiss);
      window.removeEventListener("resize", dismiss);
    };
  }, [onClose]);

  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const left = Math.max(EDGE, Math.min(menu.x, window.innerWidth - element.offsetWidth - EDGE));
    const top = Math.max(EDGE, Math.min(menu.y, window.innerHeight - element.offsetHeight - EDGE));
    element.style.left = `${String(left)}px`;
    element.style.top = `${String(top)}px`;
  }, [menu, ready, supported, sharingOpen, betaOpen, account.connected, account.canRegister]);

  // Focus the first item once the settings have loaded and the items are enabled.
  useEffect(() => {
    if (ready) ref.current?.querySelector<HTMLElement>(ITEM)?.focus();
  }, [ready]);

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const root = ref.current;
    if (root === null) return;
    const rows = [...root.querySelectorAll<HTMLElement>(ROW)];
    const itemOf = (row: HTMLElement | null) =>
      row === null ? null : row.matches(ITEM) ? row : row.querySelector<HTMLElement>(ITEM);
    const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const row = active?.closest<HTMLElement>(ROW) ?? null;
    const index = row === null ? -1 : rows.indexOf(row);
    const focusRow = (next: number) => {
      itemOf(rows[(next + rows.length) % rows.length] ?? null)?.focus();
    };
    const onTip = active?.matches(TIP) === true;
    switch (event.key) {
      case "ArrowDown":
        focusRow(index + 1);
        break;
      case "ArrowUp":
        focusRow(index - 1);
        break;
      case "Home":
        focusRow(0);
        break;
      case "End":
        focusRow(rows.length - 1);
        break;
      case "ArrowRight":
      case "ArrowLeft": {
        if (onTip) {
          // Left returns to the row; there is nothing further right than a tip.
          if (event.key === "ArrowLeft") itemOf(row)?.focus();
          else return;
          break;
        }
        // Inside a segmented control the horizontal arrows step through its own options.
        if (active?.getAttribute("role") === "menuitemradio") {
          const radios = [
            ...(active.parentElement?.querySelectorAll<HTMLElement>('[role="menuitemradio"]') ??
              []),
          ];
          const at = radios.indexOf(active);
          const step = event.key === "ArrowRight" ? 1 : -1;
          radios[(at + step + radios.length) % radios.length]?.focus();
          break;
        }
        // Right moves from a row to its "?" button.
        if (event.key === "ArrowRight") row?.querySelector<HTMLElement>(TIP)?.focus();
        else return;
        break;
      }
      case "Escape":
        // The shared tooltip closes first (TooltipLayer); Escape again closes the popover.
        if (document.querySelector('[role="tooltip"]') !== null) return;
        close(true);
        break;
      case "Tab":
        close(true);
        break;
      default:
        return;
    }
    event.preventDefault();
    event.stopPropagation();
  }

  const switchRow = (
    icon: string,
    label: string,
    tip: string,
    checked: boolean,
    onToggle: () => void,
    disabled = false,
    status?: string,
  ): ReactNode => (
    <div className="quick-settings__row">
      <button
        type="button"
        role="menuitemcheckbox"
        aria-checked={checked}
        aria-disabled={disabled || undefined}
        tabIndex={-1}
        className="quick-settings__item"
        onClick={disabled ? undefined : onToggle}
      >
        <Glyph d={icon} />
        {status === undefined ? (
          <span className="quick-settings__label">{label}</span>
        ) : (
          <span className="quick-settings__text">
            <span className="quick-settings__label">{label}</span>
            <span className="quick-settings__hint">{status}</span>
          </span>
        )}
      </button>
      <InfoTip label={about(label)} text={tip} tabIndex={-1} role="menuitem" placement="bottom" />
      <span className="quick-settings__switch" aria-hidden="true" />
    </div>
  );

  const actionRow = (
    icon: string,
    label: string,
    tip: string,
    onActivate: () => void,
    disabled = false,
  ): ReactNode => (
    <div className="quick-settings__row">
      <button
        type="button"
        role="menuitem"
        aria-disabled={disabled || undefined}
        tabIndex={-1}
        className="quick-settings__item"
        onClick={
          disabled
            ? undefined
            : () => {
                onClose();
                onActivate();
              }
        }
      >
        <Glyph d={icon} />
        <span className="quick-settings__label">{label}</span>
      </button>
      <InfoTip label={about(label)} text={tip} tabIndex={-1} role="menuitem" placement="bottom" />
      {disabled ? null : (
        <span className="quick-settings__end">
          <Glyph d={ICON.chevron} />
        </span>
      )}
    </div>
  );

  // A segmented control is one focus stop; its options are reached with the horizontal arrows.
  const choiceRow = (label: string, choices: readonly Choice[]): ReactNode => (
    <div className="quick-settings__row">
      <span className="quick-settings__label">{label}</span>
      <div role="group" aria-label={label} className="quick-settings__segments">
        {choices.map((choice) => (
          <button
            key={choice.value}
            type="button"
            role="menuitemradio"
            aria-checked={choice.checked}
            tabIndex={-1}
            className="quick-settings__segment"
            data-testid={choice.testId}
            onClick={choice.onSelect}
          >
            {choice.icon === undefined ? null : <Glyph d={choice.icon} />}
            {choice.label}
          </button>
        ))}
      </div>
    </div>
  );

  const registerHint = t("quickSettings.registerHint");

  return createPortal(
    <div
      ref={ref}
      className="quick-settings"
      role="menu"
      aria-labelledby={titleId}
      tabIndex={-1}
      onKeyDown={onKeyDown}
    >
      <div id={titleId} className="quick-settings__title">
        {t("quickSettings.label")}
      </div>
      {settings && dnd.state ? (
        <>
          <Section title={t("quickSettings.notifications")}>
            {switchRow(
              ICON.dark,
              t("quickSettings.dnd"),
              dndSource(dnd.state) === "system"
                ? t("quickSettings.dndSystemHint")
                : t("quickSettings.dndHint"),
              dnd.state.manual,
              () => {
                dnd.setManual(!dnd.state?.manual);
              },
            )}
            {switchRow(
              ICON.speech,
              t("quickSettings.readAloud"),
              readAloud.tip,
              settings.readAloud.enabled,
              () => {
                const enabled = !settings.readAloud.enabled;
                update({ readAloud: { ...settings.readAloud, enabled } });
                if (enabled) showReadAloudOnNotice();
              },
              readAloud.blocked,
              readAloud.status,
            )}
            {choiceRow(
              t("quickSettings.privateMessages"),
              PM_RULES.map((rule) => ({
                value: rule,
                label: t(`quickSettings.pm_${rule}`),
                checked: settings.privateMessages.rule === rule,
                testId: `quick-pm-${rule}`,
                onSelect: () => {
                  update({ privateMessages: { ...settings.privateMessages, rule } });
                },
              })),
            )}
          </Section>
          <Section title={t("quickSettings.voice")}>
            {choiceRow(
              t("quickSettings.talkMode"),
              TALK_MODES.map((talkMode) => ({
                value: talkMode,
                label: t(`quickSettings.talk_${talkMode}`),
                checked: settings.talkMode === talkMode,
                testId: `quick-talk-${talkMode}`,
                onSelect: () => {
                  update({ talkMode });
                },
              })),
            )}
            {switchRow(
              ICON.lowLatency,
              t("audio.lowLatency", { ns: "settings" }),
              t("audio.lowLatencyHint", { ns: "settings" }),
              settings.lowLatency,
              () => {
                update({ lowLatency: !settings.lowLatency });
              },
            )}
          </Section>
          <Section title={t("quickSettings.appearance")}>
            {choiceRow(
              t("quickSettings.theme"),
              THEMES.map((theme) => ({
                value: theme,
                label: t(`quickSettings.theme_${theme}`),
                icon: ICON[theme],
                checked: settings.theme === theme,
                onSelect: () => {
                  update({ theme });
                },
              })),
            )}
          </Section>
          {account.connected ? (
            <Section title={t("quickSettings.account")}>
              {actionRow(
                ICON.profile,
                t("quickSettings.editProfile"),
                t("quickSettings.editProfileHint"),
                account.onEditProfile,
              )}
              {account.canRegister
                ? actionRow(
                    ICON.register,
                    t("quickSettings.register"),
                    registerHint,
                    account.onRegister,
                  )
                : null}
              {account.registered
                ? actionRow(
                    ICON.register,
                    t("quickSettings.registered"),
                    registerHint,
                    account.onRegister,
                    true,
                  )
                : null}
            </Section>
          ) : null}
          {/* The same settings as the Sharing page, in its order. */}
          <CollapsibleGroup
            label={t("quickSettings.sharing")}
            open={sharingOpen}
            onToggle={() => {
              setSharingOpen(!sharingOpen);
            }}
            link={
              <button
                type="button"
                role="menuitem"
                tabIndex={-1}
                className="quick-settings__row quick-settings__link"
                onClick={() => {
                  onClose();
                  openSettingsSection("sharing");
                }}
              >
                <Glyph d={ICON.share} />
                <span className="quick-settings__label">{t("quickSettings.sharingSettings")}</span>
              </button>
            }
          >
            {switchRow(
              ICON.music,
              t("quickSettings.nowPlaying"),
              supported ? t("quickSettings.nowPlayingHint") : t("quickSettings.unsupported"),
              supported && settings.nowPlaying,
              () => {
                update({ nowPlaying: !settings.nowPlaying });
              },
              !supported,
            )}
            {switchRow(
              ICON.game,
              t("quickSettings.nowGaming"),
              gamingSupported ? t("quickSettings.nowGamingHint") : t("quickSettings.unavailable"),
              gamingSupported && settings.nowGaming,
              () => {
                update({ nowGaming: !settings.nowGaming });
              },
              !gamingSupported,
            )}
            {switchRow(
              ICON.file,
              t("quickSettings.receiveFiles"),
              t("quickSettings.receiveFilesHint"),
              settings.filesReceive,
              () => {
                update({ filesReceive: !settings.filesReceive });
              },
            )}
            {switchRow(
              ICON.history,
              t("quickSettings.historySharing"),
              t("quickSettings.historySharingHint"),
              settings.historySharing,
              () => {
                update({ historySharing: !settings.historySharing });
              },
            )}
            {switchRow(
              ICON.link,
              t("quickSettings.linkPreviews"),
              t("quickSettings.linkPreviewsHint"),
              settings.linkPreviews,
              () => {
                update({ linkPreviews: !settings.linkPreviews });
              },
            )}
            {switchRow(
              ICON.image,
              t("quickSettings.offerImages"),
              t("quickSettings.offerImagesHint"),
              settings.offerFullImages,
              () => {
                update({ offerFullImages: !settings.offerFullImages });
              },
            )}
            {switchRow(
              ICON.image,
              t("quickSettings.loadImages"),
              t("quickSettings.loadImagesHint"),
              settings.loadFullImages,
              () => {
                update({ loadFullImages: !settings.loadFullImages });
              },
            )}
          </CollapsibleGroup>
          {/* The same features as the Beta features card in Settings → Advanced & Developer. */}
          <CollapsibleGroup
            label={t("beta", { ns: "common" })}
            open={betaOpen}
            onToggle={() => {
              setBetaOpen(!betaOpen);
            }}
          >
            {switchRow(
              ICON.positional,
              t("quickSettings.positional"),
              t("quickSettings.positionalHint"),
              settings.positional.enabled,
              () => {
                update({
                  positional: { ...settings.positional, enabled: !settings.positional.enabled },
                });
              },
            )}
            {actionRow(
              ICON.radar,
              t("quickSettings.positionalViewer"),
              t("quickSettings.positionalViewerHint"),
              () => {
                openPositionalViewer(menu.opener);
              },
            )}
            {actionRow(
              ICON.plugin,
              t("betaFeatures.gamePlugins", { ns: "settings" }),
              t("quickSettings.gamePluginsHint"),
              () => {
                openSettingsAt({ section: "gaming", group: "gamePlugins.title" });
              },
            )}
          </CollapsibleGroup>
          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            className="quick-settings__row quick-settings__footer"
            onClick={() => {
              onClose();
              onOpenSettings();
            }}
          >
            {t("quickSettings.allSettings")}
            <Glyph d={ICON.settings} />
          </button>
        </>
      ) : null}
    </div>,
    document.body,
  );
}
