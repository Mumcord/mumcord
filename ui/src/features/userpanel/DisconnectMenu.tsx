import { useTranslation } from "react-i18next";
import { ContextMenu, type MenuItem, type MenuPosition } from "../../components/ContextMenu";

/** Phone handset, as on the button; marks the menu's disconnecting actions beside their text. */
const HANG_UP = "M3 14c5-5 13-5 18 0l-2.5 2.5-3-1.5v-2.5a9 9 0 0 0-5 0V15l-3 1.5z";
const SWAP = "M4 8h15l-4-4M20 16H5l4 4";
/** A filled dot in a ring: the recording symbol, as in the Apps menu. */
const RECORD = "M12 4a8 8 0 1 0 0 16a8 8 0 1 0 0-16M12 9a3 3 0 1 0 0 6a3 3 0 1 0 0-6";
const VOICE_OFF = "M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM4 4l16 16";

export interface VoiceTarget {
  serverId: number;
  label: string;
}

export interface DisconnectMenuProps {
  menu: MenuPosition;
  /** Name of the server the phone button disconnects. */
  serverLabel: string;
  /** The shown server has voice, so it can be left without disconnecting. */
  canLeaveVoice: boolean;
  /** Other connected servers voice could move to. */
  switchTargets: readonly VoiceTarget[];
  /** Number of connected servers; "all" is offered from two. */
  connectedCount: number;
  onLeaveVoice: () => void;
  /** The shown server has voice, so its call can be recorded (spec 26). */
  canRecord: boolean;
  recording: boolean;
  onToggleRecording: () => void;
  onDisconnect: () => void;
  onSwitchVoice: (serverId: number) => void;
  onDisconnectAll: () => void;
  onClose: () => void;
}

/** The phone button's menu: stop voice only, disconnect one server, move voice, or leave all. */
export function DisconnectMenu({
  menu,
  serverLabel,
  canLeaveVoice,
  switchTargets,
  connectedCount,
  onLeaveVoice,
  canRecord,
  recording,
  onToggleRecording,
  onDisconnect,
  onSwitchVoice,
  onDisconnectAll,
  onClose,
}: DisconnectMenuProps) {
  const { t } = useTranslation("userpanel");
  const { t: tr } = useTranslation("recording");
  const items: MenuItem[] = [];
  // First entry, as in the mockup (5.1).
  if (canRecord || recording) {
    items.push(
      recording
        ? { label: tr("menu.stop"), icon: RECORD, onSelect: onToggleRecording }
        : {
            label: tr("menu.start"),
            hint: tr("menu.startHint"),
            icon: RECORD,
            onSelect: onToggleRecording,
          },
    );
  }
  if (canLeaveVoice) {
    items.push({
      label: t("disconnectMenu.leaveVoice"),
      hint: t("disconnectMenu.leaveVoiceHint"),
      icon: VOICE_OFF,
      onSelect: onLeaveVoice,
    });
  }
  items.push({
    label: t("disconnect", { server: serverLabel }),
    hint: t("disconnectMenu.disconnectHint"),
    icon: HANG_UP,
    onSelect: onDisconnect,
  });
  for (const target of switchTargets) {
    items.push({
      label: t("disconnectMenu.switchTo", { server: target.label }),
      icon: SWAP,
      onSelect: () => {
        onSwitchVoice(target.serverId);
      },
    });
  }
  if (connectedCount > 1) {
    items.push({
      label: t("disconnectMenu.all"),
      hint: t("disconnectMenu.allHint"),
      icon: HANG_UP,
      danger: true,
      onSelect: onDisconnectAll,
    });
  }
  return (
    <ContextMenu menu={menu} label={t("disconnectMenu.label")} items={items} onClose={onClose} />
  );
}
