import { useState, type ComponentType } from "react";
import type { MockApi, Settings } from "../../../../api";
import type { SettingsSectionProps } from "../types";
import { SoundPacksProvider } from "./SoundPacksProvider";

/**
 * Renders a settings card the way the settings screen does: every change is applied on screen
 * and saved to the mock engine, inside the pack list provider.
 */
export function SoundsHarness({
  api,
  initial,
  Card,
}: {
  api: MockApi;
  initial: Settings;
  Card: ComponentType<SettingsSectionProps>;
}) {
  const [settings, setSettings] = useState(initial);
  return (
    <SoundPacksProvider>
      <Card
        settings={settings}
        update={(patch) => {
          setSettings((current) => {
            const next = { ...current, ...patch };
            void api.settingsUpdate(next);
            return next;
          });
        }}
      />
    </SoundPacksProvider>
  );
}
