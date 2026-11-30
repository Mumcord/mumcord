import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { getApi, toEngineError } from "../../api";

/** An access token typed in this dialog; it is stored when the dialog saves. */
export interface NewAccessToken {
  token: string;
  /** Local-only name; empty for none. */
  label: string;
}

interface AccessTokenAddFormProps {
  /** `null` while the server is not saved yet: nothing is stored to compare with. */
  serverId: number | null;
  /** Tokens already added in this dialog. */
  added: readonly NewAccessToken[];
  onAdd: (token: NewAccessToken) => void;
  onCancel: () => void;
}

type AddError = "empty" | "duplicate" | null;

/**
 * Typing a new access token (issue #870). The token field is masked like a password; a token
 * the server already has, or one added in this dialog, is refused with a note.
 */
export function AccessTokenAddForm({ serverId, added, onAdd, onCancel }: AccessTokenAddFormProps) {
  const { t } = useTranslation("servers");
  const id = useId();
  const [token, setToken] = useState("");
  const [label, setLabel] = useState("");
  const [error, setError] = useState<AddError>(null);
  const [checking, setChecking] = useState(false);
  const tokenField = useRef<HTMLInputElement>(null);

  useEffect(() => {
    tokenField.current?.focus();
  }, []);

  const add = async () => {
    const trimmed = token.trim();
    if (trimmed === "") {
      setError("empty");
      tokenField.current?.focus();
      return;
    }
    let duplicate = added.some((entry) => entry.token === trimmed);
    if (!duplicate && serverId !== null) {
      setChecking(true);
      try {
        duplicate = await getApi().accessTokenKnown(serverId, trimmed);
      } catch (cause: unknown) {
        // The engine skips a stored token on save anyway, so adding can go on.
        console.error("Checking the access token failed", toEngineError(cause).code);
      }
      setChecking(false);
    }
    if (duplicate) {
      setError("duplicate");
      tokenField.current?.focus();
      return;
    }
    onAdd({ token: trimmed, label: label.trim() });
  };

  // Enter would save the whole dialog and Escape close it: here they add or cancel.
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      void add();
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
    }
  };

  return (
    <div role="group" aria-label={t("dialog.addAccessToken")} className="servers-form__field">
      <label htmlFor={`${id}-token`}>{t("dialog.newAccessToken")}</label>
      <input
        id={`${id}-token`}
        ref={tokenField}
        type="password"
        autoComplete="off"
        spellCheck={false}
        value={token}
        aria-invalid={error !== null}
        aria-describedby={error === null ? `${id}-hint` : `${id}-error`}
        onChange={(event) => {
          setToken(event.target.value);
          setError(null);
        }}
        onKeyDown={onKeyDown}
      />
      {error !== null && (
        <p id={`${id}-error`} className="servers-form__error" role="alert">
          {error === "empty" ? t("dialog.accessTokenEmpty") : t("dialog.accessTokenDuplicate")}
        </p>
      )}
      <label htmlFor={`${id}-label`}>{t("dialog.accessTokenLabel")}</label>
      <input
        id={`${id}-label`}
        value={label}
        aria-describedby={`${id}-label-hint`}
        onChange={(event) => {
          setLabel(event.target.value);
        }}
        onKeyDown={onKeyDown}
      />
      <p id={`${id}-label-hint`} className="servers-form__hint">
        {t("dialog.accessTokenLabelHint")}
      </p>
      <div className="servers-tokens__actions">
        <button
          type="button"
          className="button"
          disabled={checking}
          onClick={() => {
            void add();
          }}
        >
          {t("dialog.accessTokenAdd")}
        </button>
        <button type="button" className="button" onClick={onCancel}>
          {t("dialog.accessTokenCancel")}
        </button>
      </div>
      <p id={`${id}-hint`} className="servers-form__hint">
        {t("dialog.accessTokenAddHint")}
      </p>
    </div>
  );
}
