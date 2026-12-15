/**
 * "Apps" button left of the image picker (FR-2.65) with a menu of start actions: "Share your screen"
 * (or pause, stop and viewers while sharing), "Watch together" (paste a YouTube link), "Turn on
 * camera" (FR-8.9) and "Start recording…" / "Stop recording" (spec 26), then the plugins' items
 * (FR-9.53). Shown
 * only in the chat of the channel the user is in by voice; disabled entries show their reason.
 */
import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { useSelectedConversation, useServerState, useShownServerId } from "../channels";
import { useEmbedsAllowed } from "../../app/preferences";
import { useOpenPrivacySettings } from "../../app/view";
import { getApi } from "../../api";
import { ComposerIcon } from "../../components/ComposerIcon";
import {
  ShareStartDialog,
  Viewers,
  shareBlockText,
  useOwnShare,
  useShareActions,
} from "../screenshare";
import { WatchLinkDialog, useWatchParty } from "../watchparty";
import { AppsMenuIcon } from "./appsMenuIcons";
import { PluginMenuItems } from "../plugins/appmenu";
import { CameraMenuItem } from "../camera/CameraMenuItem";
import { RecordingMenuItem } from "../recording/RecordingMenuItem";
import "./chatActionRow.css";

const APPS_ICON = "M5 5h5v5H5zM14 5h5v5h-5zM5 14h5v5H5zM14 14h5v5h-5z";

export function ChatActionRow() {
  const { t } = useTranslation("chat");
  const { t: tShare } = useTranslation("screenshare");
  const { t: tP2p } = useTranslation("p2p");
  const { t: tParty } = useTranslation("watchparty");
  const serverId = useShownServerId();
  const { conversation } = useSelectedConversation();
  const { users, channels, selfSession, connected } = useServerState();
  const party = useWatchParty(serverId);
  const embeds = useEmbedsAllowed();
  const openPrivacy = useOpenPrivacySettings();
  const [open, setOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const wrapper = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const share = useOwnShare();
  const shareActions = useShareActions(share);
  const menuId = useId();
  const shareErrorId = useId();

  useEffect(() => {
    if (!menuOpen) return;
    wrapper.current?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
    const onPointerDown = (event: PointerEvent) => {
      if (!(event.target instanceof Node && wrapper.current?.contains(event.target))) {
        setMenuOpen(false);
      }
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [menuOpen]);

  const ownChannel = selfSession === null ? undefined : users.get(selfSession)?.channelId;
  if (
    serverId === null ||
    conversation?.kind !== "channel" ||
    ownChannel === undefined ||
    conversation.channelId !== ownChannel
  ) {
    return null;
  }

  // Watch together loads YouTube, so it follows the "link previews and embeds" privacy switch.
  const embedsOff = connected && !embeds;
  const reason = !connected ? t("actions.notConnected") : embedsOff ? tParty("embedsOff") : null;
  const partyRunning = party?.party.channelId === ownChannel;

  const closeMenu = (returnFocus: boolean) => {
    setMenuOpen(false);
    if (returnFocus) trigger.current?.focus();
  };

  const onMenuKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const items = [...event.currentTarget.querySelectorAll<HTMLElement>('[role="menuitem"]')];
    const index = items.findIndex((item) => item === document.activeElement);
    const focusAt = (next: number) => {
      items[(next + items.length) % items.length]?.focus();
    };
    switch (event.key) {
      case "ArrowDown":
        focusAt(index + 1);
        break;
      case "ArrowUp":
        focusAt(index - 1);
        break;
      case "Home":
        focusAt(0);
        break;
      case "End":
        focusAt(items.length - 1);
        break;
      case "Escape":
      case "Tab":
        closeMenu(true);
        break;
      default:
        return;
    }
    event.preventDefault();
    event.stopPropagation();
  };

  const sharing = share.own;
  const shareReason = share.block === null ? null : shareBlockText(tShare, tP2p, share.block);
  const watchLabel = partyRunning ? t("actions.addToPlaylist") : tParty("watchTogether");

  const item = (
    label: string,
    reasonText: string | null,
    run: () => void,
    extra?: { onFocus?: () => void; icon?: "screen" | "watch" },
  ) => (
    <button
      type="button"
      role="menuitem"
      tabIndex={-1}
      className="server-menu__item chat-apps__item"
      aria-disabled={reasonText !== null || undefined}
      onFocus={extra?.onFocus}
      onClick={() => {
        if (reasonText !== null) return;
        closeMenu(true);
        run();
      }}
    >
      {extra?.icon !== undefined && <AppsMenuIcon name={extra.icon} />}
      <span className="chat-apps__text">
        {label}
        {reasonText !== null && <span className="chat-apps__reason">{reasonText}</span>}
      </span>
    </button>
  );

  return (
    <div className="chat-apps" ref={wrapper}>
      <button
        ref={trigger}
        type="button"
        className="chat-composer__icon chat-apps__button"
        data-tour="apps"
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        aria-controls={menuOpen ? menuId : undefined}
        aria-label={sharing === null ? t("actions.apps") : t("actions.appsLive")}
        data-tooltip={t("actions.apps")}
        onClick={() => {
          setMenuOpen((open) => !open);
        }}
      >
        <ComposerIcon d={APPS_ICON} />
        {sharing !== null && <span className="chat-apps__live" aria-hidden="true" />}
      </button>
      {menuOpen && (
        <div
          id={menuId}
          className="server-menu chat-apps__menu"
          role="menu"
          aria-label={t("actions.label")}
          tabIndex={-1}
          onKeyDown={onMenuKey}
        >
          {sharing === null ? (
            item(
              shareActions.starting ? tShare("choosing") : tShare("shareYourScreen"),
              shareReason,
              () => void shareActions.start(),
              { onFocus: () => void share.recheck(), icon: "screen" },
            )
          ) : (
            <>
              {share.serverId !== null &&
                item(
                  sharing.paused ? tShare("resumeSharing") : tShare("pauseSharing"),
                  null,
                  () => {
                    if (share.serverId === null) return;
                    getApi()
                      .screenShareSetPaused(share.serverId, !sharing.paused)
                      .catch((error: unknown) => {
                        console.error("Changing the screen share failed", error);
                      });
                  },
                )}
              {item(tShare("stop"), null, shareActions.stop)}
              {share.serverId !== null && (
                <div
                  role="group"
                  aria-label={tShare("viewersLabel")}
                  className="chat-apps__viewers"
                >
                  <Viewers serverId={share.serverId} own={sharing} />
                </div>
              )}
            </>
          )}
          {item(
            watchLabel,
            reason,
            () => {
              setOpen(true);
            },
            { icon: "watch" },
          )}
          {embedsOff && openPrivacy !== null && item(tParty("openPrivacy"), null, openPrivacy)}
          <CameraMenuItem
            serverId={serverId}
            channelName={channels.get(ownChannel)?.name ?? ""}
            onChosen={() => {
              closeMenu(true);
            }}
          />
          <RecordingMenuItem
            serverId={serverId}
            onChosen={() => {
              closeMenu(true);
            }}
          />
          <PluginMenuItems
            onChosen={() => {
              closeMenu(true);
            }}
          />
        </div>
      )}
      {shareActions.failed !== null && (
        <p id={shareErrorId} className="chat-actions__error visually-hidden" role="alert">
          {tShare(shareActions.failed)}
        </p>
      )}
      {shareActions.startDialog !== null && <ShareStartDialog {...shareActions.startDialog} />}
      {open && (
        <WatchLinkDialog
          serverId={serverId}
          onClose={() => {
            setOpen(false);
          }}
        />
      )}
    </div>
  );
}
