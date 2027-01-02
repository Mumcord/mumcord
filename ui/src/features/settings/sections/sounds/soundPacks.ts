import { createContext, useContext } from "react";
import { getApi, type PackInfo } from "../../../../api";
import type { UpdateSettings } from "../../useSettings";

export interface SoundPacks {
  /** Bundled packs first, then the imported ones; empty while loading. */
  packs: readonly PackInfo[];
  /** Reads the list again after an install or a removal. */
  reload: () => void;
}

export const SoundPacksContext = createContext<SoundPacks>({
  packs: [],
  reload: () => undefined,
});

export function useSoundPacks(): SoundPacks {
  return useContext(SoundPacksContext);
}

/**
 * The pack commands change the chosen pack and the own sounds in the engine; this copies the
 * engine's values into the settings screen so the cards and rows follow.
 */
export async function syncSoundSettings(update: UpdateSettings): Promise<void> {
  const fresh = await getApi().settingsGet();
  update({
    soundPack: fresh.soundPack,
    soundFallbackPack: fresh.soundFallbackPack,
    soundTheme: fresh.soundTheme,
    customSounds: fresh.customSounds,
  });
}

/** Logs a failed preview; a preview is a nicety and never worth an error on screen. */
export function preview(play: () => Promise<null>, what: string): void {
  play().catch((error: unknown) => {
    console.error(`Previewing ${what} failed`, error);
  });
}
