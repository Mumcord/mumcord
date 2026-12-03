import { useSyncExternalStore } from "react";
import {
  getApi,
  type RecordingSaved,
  type RecordingStartFailure,
  type RecordingStatus,
  type RepairedRecording,
  type User,
} from "../../api";
import { getServerStateOf, getVoiceServerId, selfUser } from "../channels/serverStore";

/** What the recording UI shows besides the strip: the start dialog, the notice or a message. */
export type RecordingPrompt =
  | { kind: "none" }
  /** The one-time consent notice; `then` says what "I understand" continues with. */
  | { kind: "notice"; then: "dialog" | "start" }
  | { kind: "dialog" }
  | { kind: "saved"; saved: RecordingSaved }
  | { kind: "repaired"; repaired: RepairedRecording }
  /** The start was refused; the reason is shown as a message (hotkey) or in the dialog. */
  | { kind: "failed"; failure: RecordingStartFailure };

export interface RecordingState {
  status: RecordingStatus | null;
  prompt: RecordingPrompt;
}

let state: RecordingState = { status: null, prompt: { kind: "none" } };
const listeners = new Set<() => void>();
let started = false;

function set(next: Partial<RecordingState>): void {
  state = { ...state, ...next };
  for (const listener of listeners) listener();
}

/** Follows the engine's recording events; started once by the first subscriber. */
function start(): void {
  if (started) return;
  started = true;
  const api = getApi();
  api.on("recordingChanged", ({ status }) => {
    set({ status });
  });
  api.on("recordingSaved", (saved) => {
    set({ status: null, prompt: { kind: "saved", saved } });
  });
  void api.recordingStatus().then((status) => {
    set({ status });
  });
  // A crash or power loss left a recording open: it is repaired now and the user told once.
  api.recordingRepair().then(
    (repaired) => {
      const last = repaired.at(-1);
      if (last) set({ prompt: { kind: "repaired", repaired: last } });
    },
    (e: unknown) => {
      console.warn("repairing interrupted recordings failed", e);
    },
  );
}

function subscribe(listener: () => void): () => void {
  start();
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useRecording(): RecordingState {
  return useSyncExternalStore(subscribe, () => state);
}

export function getRecording(): RecordingState {
  return state;
}

export function setPrompt(prompt: RecordingPrompt): void {
  set({ prompt });
}

/** The status the engine sends right after a start, shown before its first event arrives. */
export function setStarted(): void {
  if (state.status === null) {
    set({
      status: {
        elapsedMs: 0,
        bytes: 0,
        slowDisk: false,
        reconnecting: false,
        tooManyPeople: false,
      },
    });
  }
}

/** Test helper: back to the start. */
export function resetRecordingStore(): void {
  state = { status: null, prompt: { kind: "none" } };
  started = false;
  listeners.clear();
}

/**
 * Whether `user` records: their flag from the server, or for the own user on the voice server
 * already from the local state, before the server echoes the flag (FR-26.41).
 */
export function useIsRecording(user: User): boolean {
  const { status } = useRecording();
  if (user.recording) return true;
  if (status === null) return false;
  const voice = getVoiceServerId();
  return voice !== null && selfUser(getServerStateOf(voice))?.session === user.session;
}
