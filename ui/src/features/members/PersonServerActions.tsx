import type { ServerActions } from "../contextactions";

interface PersonServerActionsProps {
  serverActions: ServerActions;
  /** Closes the menu and puts focus back on its opener before the click is sent. */
  close: () => void;
}

/**
 * The server's own entries in the person menu (spec 24): a divider, the "Server actions"
 * heading and one plain row per entry, without an icon but aligned with the icon rows. Nothing
 * at all when the server announced none.
 */
export function PersonServerActions({ serverActions, close }: PersonServerActionsProps) {
  const { actions, group, trigger } = serverActions;
  if (actions.length === 0) return null;
  return (
    <>
      <div role="separator" className="person-menu__separator" />
      <div role="group" aria-label={group.label} className="server-menu__group">
        <div className="server-menu__heading" aria-hidden="true">
          {group.heading}
        </div>
        {actions.map((action) => (
          <button
            key={action.key}
            type="button"
            role="menuitem"
            tabIndex={-1}
            className="server-menu__item person-menu__item"
            data-tooltip={action.label}
            onClick={() => {
              close();
              trigger(action);
            }}
          >
            <span className="person-menu__icon-space" aria-hidden="true" />
            <span className="person-menu__server-label">{action.label}</span>
          </button>
        ))}
      </div>
    </>
  );
}
