import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { getApi, type TelemetryPreview, type TelemetryPreviewSource } from "../../api";
import { installRows, metricsGroups, type PreviewGroup, type PreviewRow } from "./previewRows";
import "../app/app.css";
import "./telemetry.css";

const loadPreview = () => getApi().telemetryPreview();

/** Left column: the machine and the voice; right column: the connection and the shares. */
const LEFT_COLUMN: ReadonlySet<PreviewGroup["kind"]> = new Set(["system", "voice"]);

type Load =
  { state: "loading" } | { state: "failed" } | { state: "ready"; preview: TelemetryPreview };

function Rows({ rows }: { rows: PreviewRow[] }) {
  return (
    <dl className="whats-sent__rows">
      {rows.map((row) => (
        <div key={row.label} className="whats-sent__row">
          <dt>{row.label}</dt>
          <dd>{row.value}</dd>
        </div>
      ))}
    </dl>
  );
}

function Groups({ groups }: { groups: PreviewGroup[] }) {
  return groups.map((group, index) => (
    // Two shares of one kind share a title, so the position keeps the keys apart.
    <div key={`${String(index)}-${group.title}`} className="whats-sent__group">
      <h4 className="whats-sent__group-title">{group.title}</h4>
      <Rows rows={group.rows} />
    </div>
  ));
}

function Report({
  title,
  when,
  source,
  children,
}: {
  title: string;
  when: string;
  source: TelemetryPreviewSource | null;
  children: ReactNode;
}) {
  const { t } = useTranslation("settings");
  const titleId = useId();
  return (
    <section className="whats-sent__report" aria-labelledby={titleId}>
      <div className="whats-sent__head">
        <h3 id={titleId}>{title}</h3>
        <span>{when}</span>
      </div>
      {source !== null && <p className="whats-sent__source">{t(`whatsSent.source.${source}`)}</p>}
      {children}
    </section>
  );
}

/**
 * "What Mumcord sends" (#908): both reports with the values the engine would send, built by the
 * same code that sends them. Only the fields a report carries are listed. Escape and Close end
 * it; the native modal dialog keeps the focus inside and returns it to the opener.
 */
export function WhatsSentDialog({
  onClose,
  load = loadPreview,
}: {
  onClose: () => void;
  load?: () => Promise<TelemetryPreview>;
}) {
  const { t, i18n } = useTranslation("settings");
  const [state, setState] = useState<Load>({ state: "loading" });
  const ref = useRef<HTMLDialogElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const introId = useId();

  useEffect(() => {
    let active = true;
    load().then(
      (preview) => {
        if (active) setState({ state: "ready", preview });
      },
      (error: unknown) => {
        console.error("Loading the data donation preview failed", error);
        if (active) setState({ state: "failed" });
      },
    );
    return () => {
      active = false;
    };
  }, [load]);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialog.showModal();
    closeRef.current?.focus();
    return () => {
      if (dialog.open) dialog.close();
      if (opener?.isConnected) opener.focus();
    };
  }, []);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    const onCancel = (event: Event) => {
      event.preventDefault();
      onClose();
    };
    dialog.addEventListener("cancel", onCancel);
    return () => {
      dialog.removeEventListener("cancel", onCancel);
    };
  }, [onClose]);

  const locale = i18n.resolvedLanguage ?? i18n.language;

  function body() {
    if (state.state === "loading") return <p role="status">{t("common:loading")}</p>;
    if (state.state === "failed") {
      return (
        <p role="alert" className="app-dialog__error">
          {t("whatsSent.failed")}
        </p>
      );
    }
    const { install, installSource, metrics, metricsSource } = state.preview;
    const groups = metrics === null ? [] : metricsGroups(metrics, t, locale);
    const left = groups.filter((group) => LEFT_COLUMN.has(group.kind));
    const right = groups.filter((group) => !LEFT_COLUMN.has(group.kind));
    return (
      <>
        <Report
          title={t("whatsSent.installTitle")}
          when={t("whatsSent.installWhen")}
          source={install === null ? null : installSource}
        >
          {install === null ? (
            <p className="settings-hint">{t("whatsSent.notCovered")}</p>
          ) : (
            <div className="whats-sent__box">
              <Rows rows={installRows(install, t)} />
            </div>
          )}
        </Report>
        <Report
          title={t("whatsSent.metricsTitle")}
          when={t("whatsSent.metricsWhen")}
          source={metrics === null ? null : metricsSource}
        >
          {metrics === null ? (
            <p className="settings-hint">{t("whatsSent.notCovered")}</p>
          ) : (
            <div className="whats-sent__columns">
              <div className="whats-sent__box">
                <Groups groups={left} />
              </div>
              {right.length > 0 && (
                <div className="whats-sent__box">
                  <Groups groups={right} />
                </div>
              )}
            </div>
          )}
        </Report>
      </>
    );
  }

  return (
    // Escape is handled here so that it closes only this dialog, not the settings overlay below.
    // eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions
    <dialog
      ref={ref}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }}
      className="app-dialog whats-sent"
      aria-modal="true"
      aria-labelledby={titleId}
      aria-describedby={introId}
    >
      <h2 id={titleId} className="app-dialog__title">
        {t("whatsSent.title")}
      </h2>
      <p id={introId} className="whats-sent__intro">
        {t("whatsSent.intro")}
      </p>
      {body()}
      <p className="whats-sent__never">{t("helpImprove.neverSent")}</p>
      <div className="app-dialog__actions">
        <button ref={closeRef} type="button" className="button button--primary" onClick={onClose}>
          {t("common:close")}
        </button>
      </div>
    </dialog>
  );
}
