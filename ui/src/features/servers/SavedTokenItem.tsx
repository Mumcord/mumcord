import { useEffect, useRef, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

interface SavedTokenItemProps {
  /** The shown name: the own label, else the default. */
  name: string;
  /** The default name an empty label goes back to. */
  fallback: string;
  /** The label as currently typed; only read while editing. */
  label: string;
  editing: boolean;
  /** Without it the token has no rename (a token added in this dialog takes its name there). */
  onToggleEdit?: () => void;
  onRename?: (label: string) => void;
  onRemove: () => void;
  /** Extra lines below the name, e.g. the channels or "Sent on connect". */
  children?: ReactNode;
}

/**
 * One stored token in the server settings (issue #146, #870): its name and a mask, never the
 * secret itself, with rename and remove buttons.
 */
export function SavedTokenItem({
  name,
  fallback,
  label,
  editing,
  onToggleEdit,
  onRename,
  onRemove,
  children,
}: SavedTokenItemProps) {
  const { t } = useTranslation("servers");
  const nameField = useRef<HTMLInputElement>(null);

  // The name field replaces the row text, so focus moves into it.
  useEffect(() => {
    if (editing) nameField.current?.focus();
  }, [editing]);

  return (
    <li className="servers-tokens__item">
      <div className="servers-tokens__text">
        {editing && onRename ? (
          <input
            className="input"
            aria-label={t("dialog.channelPasswordName", { name: fallback })}
            placeholder={fallback}
            value={label}
            ref={nameField}
            onChange={(event) => {
              onRename(event.target.value);
            }}
            onKeyDown={(event) => {
              // Enter would save the whole dialog and Escape close it: here both only end
              // the rename.
              if (event.key === "Enter" || event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                onToggleEdit?.();
              }
            }}
          />
        ) : (
          <span>
            {name} <span aria-hidden="true">••••••••</span>
          </span>
        )}
        {children}
      </div>
      <div className="servers-tokens__actions">
        {onToggleEdit && (
          <button
            type="button"
            className="button"
            aria-label={editing ? undefined : t("dialog.renameChannelPassword", { name })}
            onClick={onToggleEdit}
          >
            {editing ? t("dialog.renameDone") : t("dialog.rename")}
          </button>
        )}
        <button
          type="button"
          className="button"
          aria-label={t("dialog.removeChannelPassword", { name })}
          onClick={onRemove}
        >
          {t("dialog.remove")}
        </button>
      </div>
    </li>
  );
}
