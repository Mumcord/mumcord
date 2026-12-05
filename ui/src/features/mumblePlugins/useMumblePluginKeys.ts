import { useEffect, useMemo } from "react";
import { getApi } from "../../api";
import { forwardable, keyListenerNames } from "./pluginKeys";
import { useMumblePlugins } from "./useMumblePlugins";

/**
 * Forwards the main window's key presses and releases to the Mumble plugins that receive them
 * (spec 19, FR-19.104 … FR-19.109) and returns those plugins' names for the indicator. While
 * the list is empty, no key listener is installed. Keys typed into text fields never leave the
 * page; key names are never logged.
 */
export function useMumblePluginKeys(): readonly string[] {
  const { overview } = useMumblePlugins();
  const plugins = overview?.plugins;
  const names = useMemo(() => (plugins ? keyListenerNames(plugins) : []), [plugins]);
  const listening = names.length > 0;

  useEffect(() => {
    if (!listening) return;
    const api = getApi();
    const forward = (pressed: boolean) => (event: KeyboardEvent) => {
      if (!forwardable(event)) return;
      api.mumblePluginsKeyEvent(event.key, pressed).catch((e: unknown) => {
        console.error("Forwarding a key to Mumble plugins failed", e);
      });
    };
    const down = forward(true);
    const up = forward(false);
    // Capture phase, so keys the page handles itself (shortcuts) still reach the plugins, as
    // in the official Mumble client.
    window.addEventListener("keydown", down, true);
    window.addEventListener("keyup", up, true);
    return () => {
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("keyup", up, true);
    };
  }, [listening]);

  return names;
}
