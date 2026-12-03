/**
 * The "Server actions" block of a menu (spec 24, FR-24.9 – FR-24.12): the server's entries for
 * one place, in the server's order, ready for the menus. Labels are the server's plain text; they
 * are shown as they are and never translated.
 */
import { useTranslation } from "react-i18next";
import type { ContextAction, ContextActionTarget } from "../../api";
import { useServers } from "../servers/store";
import { displayName } from "../servers/format";
import type { MenuGroup, MenuItem } from "../servers/ServerMenu";
import { useContextActions, type ContextActionPlace } from "./contextActionsStore";
import { triggerContextAction } from "./trigger";

export interface ServerActions {
  /** The server's entries for the target's place; empty when it announced none. */
  actions: readonly ContextAction[];
  /** The visible heading and the group's accessible name (section 5.2). */
  group: MenuGroup;
  /** Sends the click and shows its toast; close the menu first. */
  trigger: (action: ContextAction) => void;
}

function placeOf(target: ContextActionTarget): ContextActionPlace {
  switch (target.kind) {
    case "server":
      return "server";
    case "channel":
      return "channel";
    case "person":
      return "user";
  }
}

export function useServerActions(
  serverId: number | null,
  target: ContextActionTarget,
): ServerActions {
  const { t } = useTranslation("contextActions");
  const { t: tConnection } = useTranslation("connection");
  const { servers } = useServers();
  const actions = useContextActions(serverId, placeOf(target));
  const saved = servers.find((server) => server.id === serverId);
  const serverName = saved === undefined ? "" : displayName(saved);
  return {
    actions,
    group: {
      id: "server-actions",
      heading: t("heading"),
      label: t("groupLabel", { server: serverName }),
    },
    trigger: (action) => {
      if (serverId === null) return;
      void triggerContextAction(serverId, action.key, target, { t, tConnection, serverName });
    },
  };
}

/**
 * The block as items of a `ServerMenu`: after Mumcord's own items and before "Admin ▸"
 * (FR-24.10). `closeMenu` runs before the click is sent, so focus is back on the opener.
 */
export function serverActionItems(
  { actions, group, trigger }: ServerActions,
  closeMenu: () => void,
): MenuItem[] {
  return actions.map((action) => ({
    id: `server-action-${String(action.key)}`,
    label: action.label,
    tooltip: action.label,
    group,
    onSelect: () => {
      closeMenu();
      trigger(action);
    },
  }));
}
