import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { getApi, toEngineError, type SavedChannelPassword } from "../../api";
import { AccessTokenAddForm, type NewAccessToken } from "./AccessTokenAddForm";
import { channelPasswordName } from "./channelPasswordName";
import { SavedTokenItem } from "./SavedTokenItem";

interface AccessTokenSectionProps {
  /** `null` for a server that is not saved yet: it has no stored tokens. */
  serverId: number | null;
  /** Positions of stored tokens marked for removal; the dialog removes them on save. */
  removed: readonly number[];
  onRemove: (index: number) => void;
  /** New names by position; the dialog saves them on save. An empty one means the default. */
  renamed: ReadonlyMap<number, string>;
  onRename: (index: number, label: string) => void;
  /** Tokens typed in this dialog; the dialog stores them on save. */
  added: readonly NewAccessToken[];
  onAdd: (token: NewAccessToken) => void;
  onRemoveAdded: (index: number) => void;
}

interface Shown {
  saved: SavedChannelPassword;
  /** Position in the server's token list. */
  index: number;
}

/**
 * The server's access tokens (issue #870) in two groups: tokens the user added here, and
 * channel passwords remembered when a protected channel accepted them (FR-2.78, issue #146).
 * Both are Mumble access tokens and sent on every connect. Stored tokens are only shown
 * masked: the engine never hands them out, so changing one means removing it and adding the
 * new one.
 */
export function AccessTokenSection({
  serverId,
  removed,
  onRemove,
  renamed,
  onRename,
  added,
  onAdd,
  onRemoveAdded,
}: AccessTokenSectionProps) {
  const { t, i18n } = useTranslation("servers");
  const id = useId();
  const [saved, setSaved] = useState<SavedChannelPassword[]>([]);
  const [editing, setEditing] = useState<number | null>(null);
  const [adding, setAdding] = useState(false);
  const addButton = useRef<HTMLButtonElement>(null);
  const closedForm = useRef(false);

  // Back on the button that opened the form, so keyboard users keep their place.
  useEffect(() => {
    if (!adding && closedForm.current) addButton.current?.focus();
  }, [adding]);
  const closeForm = () => {
    closedForm.current = true;
    setAdding(false);
  };

  useEffect(() => {
    if (serverId === null) return;
    let current = true;
    getApi()
      .channelPasswords(serverId)
      .then(
        (loaded) => {
          if (current) setSaved(loaded);
        },
        (cause: unknown) => {
          console.error("Reading the access tokens failed", toEngineError(cause).code);
        },
      );
    return () => {
      current = false;
    };
  }, [serverId]);

  const shown = saved
    .map((entry, index) => ({ saved: entry, index }))
    .filter(({ index }) => !removed.includes(index));
  // Tokens the server never accepted for a channel are plain access tokens.
  const tokens = shown.filter(({ saved: entry }) => entry.channels.length === 0);
  const passwords = shown.filter(({ saved: entry }) => entry.channels.length > 0);
  const empty = tokens.length === 0 && passwords.length === 0 && added.length === 0;

  const lastUsed = (at: string) =>
    t("dialog.channelPasswordLastUsed", {
      when: new Intl.DateTimeFormat(i18n.language, {
        dateStyle: "medium",
        timeStyle: "short",
      }).format(new Date(at)),
    });

  const item = ({ saved: entry, index }: Shown, number: number) => {
    const label = renamed.get(index) ?? entry.label ?? "";
    const name = channelPasswordName(t, entry, number, label);
    const isEditing = editing === index;
    return (
      <SavedTokenItem
        key={index}
        name={name}
        fallback={channelPasswordName(t, entry, number, "")}
        label={label}
        editing={isEditing}
        onToggleEdit={() => {
          setEditing(isEditing ? null : index);
        }}
        onRename={(next) => {
          onRename(index, next);
        }}
        onRemove={() => {
          if (isEditing) setEditing(null);
          onRemove(index);
        }}
      >
        {entry.channels.length === 0 && (
          <span className="servers-form__hint">{t("dialog.accessTokenSent")}</span>
        )}
        {entry.channels.map((channel) => (
          <span key={channel.channelId} className="servers-form__hint">
            {channel.path.join(" › ")}
            {channel.found === false && ` ${t("dialog.channelPasswordNotFound")}`}
          </span>
        ))}
        {entry.lastUsedAt !== null && (
          <span className="servers-form__hint">{lastUsed(entry.lastUsedAt)}</span>
        )}
      </SavedTokenItem>
    );
  };

  return (
    <>
      {empty ? (
        <div className="servers-form__field">
          <p className="servers-form__hint">{t("dialog.accessTokensIntroEmpty")}</p>
          <details>
            <summary>{t("dialog.accessTokensWhere")}</summary>
            <p className="servers-form__hint">{t("dialog.accessTokensWhereText")}</p>
          </details>
          <p className="servers-form__hint">{t("dialog.accessTokensNone")}</p>
        </div>
      ) : (
        <p className="servers-form__hint">{t("dialog.accessTokensIntro")}</p>
      )}
      {(tokens.length > 0 || added.length > 0) && (
        <div className="servers-form__field">
          <span id={`${id}-tokens`}>{t("dialog.accessTokens")}</span>
          <ul className="servers-tokens" aria-labelledby={`${id}-tokens`}>
            {tokens.map((entry, position) => item(entry, position + 1))}
            {added.map((entry, position) => {
              const number = tokens.length + position + 1;
              const name = entry.label === "" ? t("dialog.accessToken", { number }) : entry.label;
              return (
                <SavedTokenItem
                  key={`added-${String(position)}`}
                  name={name}
                  fallback={name}
                  label={entry.label}
                  editing={false}
                  onRemove={() => {
                    onRemoveAdded(position);
                  }}
                >
                  <span className="servers-form__hint">{t("dialog.accessTokenPending")}</span>
                </SavedTokenItem>
              );
            })}
          </ul>
        </div>
      )}
      {passwords.length > 0 && (
        <div className="servers-form__field">
          <span id={`${id}-passwords`}>{t("dialog.channelPasswords")}</span>
          <ul className="servers-tokens" aria-labelledby={`${id}-passwords`}>
            {passwords.map((entry, position) => item(entry, position + 1))}
          </ul>
          <p className="servers-form__hint">{t("dialog.channelPasswordsHint")}</p>
        </div>
      )}
      {adding ? (
        <AccessTokenAddForm
          serverId={serverId}
          added={added}
          onAdd={(token) => {
            onAdd(token);
            closeForm();
          }}
          onCancel={closeForm}
        />
      ) : (
        <div className="servers-form__field">
          <button
            ref={addButton}
            type="button"
            className="button"
            onClick={() => {
              setAdding(true);
            }}
          >
            {t("dialog.addAccessToken")}
          </button>
        </div>
      )}
      <p className="servers-form__hint">{t("dialog.accessTokensSaveHint")}</p>
    </>
  );
}
