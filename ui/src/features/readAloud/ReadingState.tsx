import { useTranslation } from "react-i18next";
import type { ReadingMark } from "./readAloudStore";
import { skipReading, stopReadingAloud } from "./readingActions";
import "./readAloud.css";

function run(action: () => Promise<void>): void {
  action().catch((error: unknown) => {
    console.error("Controlling read aloud failed", error);
  });
}

/**
 * Under a chat message that read aloud has (spec 22 section 5.3): the pill with Skip and Stop
 * all while it is spoken, a quiet line while it waits. The pill is no live region: announcing
 * it would be spoken over the message itself (FR-22.46).
 */
export function ReadingState({ mark, tabIndex }: { mark: ReadingMark; tabIndex: number }) {
  const { t } = useTranslation("chat");
  if (mark.kind === "waiting") {
    return (
      <p className="reading-waiting">
        {mark.more > 0 ? t("reading.waitingMore", { number: mark.more }) : t("reading.waiting")}
      </p>
    );
  }
  return (
    <div className="reading-pill">
      <span className="reading-pill__bars" aria-hidden="true">
        <i />
        <i />
        <i />
        <i />
      </span>
      {t("reading.label")}
      <button
        type="button"
        className="reading-pill__button"
        tabIndex={tabIndex}
        aria-label={t("reading.skipLabel")}
        onClick={() => {
          run(skipReading);
        }}
      >
        {t("reading.skip")}
      </button>
      <button
        type="button"
        className="reading-pill__button"
        tabIndex={tabIndex}
        aria-label={t("reading.stopAllLabel")}
        onClick={() => {
          run(stopReadingAloud);
        }}
      >
        {t("reading.stopAll")}
      </button>
    </div>
  );
}
