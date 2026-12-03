import { useCallback, useEffect, useState } from "react";
import { getApi, type SpeechVoice } from "../../api";
import { setReadAloudStatus } from "./readAloudStore";

export interface ReadAloudCheck {
  /** The system's voices; empty until checked or while unavailable. */
  voices: SpeechVoice[];
  /** A screen reader is running, as far as the system says (FR-22.45). */
  screenReader: boolean;
  checking: boolean;
  /** "Check again" (FR-22.48). */
  checkAgain: () => void;
}

/** Asks the system for its voices when the caller mounts and on "Check again". */
export function useReadAloudCheck(enabled = true): ReadAloudCheck {
  const [voices, setVoices] = useState<SpeechVoice[]>([]);
  const [screenReader, setScreenReader] = useState(false);
  const [round, setRound] = useState(0);
  const [done, setDone] = useState(-1);

  useEffect(() => {
    if (!enabled) return;
    let active = true;
    getApi()
      .readAloudCheck()
      .then(
        (result) => {
          if (!active) return;
          setVoices(result.voices);
          setScreenReader(result.screenReader);
          setReadAloudStatus(result.status);
        },
        (error: unknown) => {
          console.error("Checking read aloud failed", error);
        },
      )
      .finally(() => {
        if (active) setDone(round);
      });
    return () => {
      active = false;
    };
  }, [enabled, round]);

  const checkAgain = useCallback(() => {
    setRound((r) => r + 1);
  }, []);
  return { voices, screenReader, checking: enabled && done !== round, checkAgain };
}
