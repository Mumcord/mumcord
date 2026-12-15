import { describe, expect, it } from "vitest";
import {
  ariaShortcut,
  canonicalCombo,
  keyHint,
  keyParts,
  sameAction,
  typingTarget,
} from "./hotkeyKeys";

describe("hotkey keys", () => {
  it("turns a key press into the stored form", () => {
    expect(canonicalCombo("Ctrl+KeyA")).toBe("Ctrl+A");
    expect(canonicalCombo("Shift+Digit1")).toBe("Shift+1");
    expect(canonicalCombo("F9")).toBe("F9");
  });

  it("writes keys for display, with Cmd and symbols on macOS", () => {
    expect(keyParts("Super+Comma", false)).toEqual(["Super", ","]);
    expect(keyParts("Super+M", true)).toEqual(["Cmd", "M"]);
    expect(keyHint("Ctrl+Shift+M", false)).toBe("Ctrl+Shift+M");
    expect(keyHint("Super+Shift+Comma", true)).toBe("⌘⇧,");
    expect(ariaShortcut("Ctrl+Super+Comma")).toBe("Control+Meta+,");
  });

  it("tells switch-channel rows apart by server and path", () => {
    const a = { kind: "switchChannel", serverId: 1, path: ["A", "B"] } as const;
    expect(sameAction(a, { ...a, path: ["A", "B"] })).toBe(true);
    expect(sameAction(a, { ...a, path: ["A"] })).toBe(false);
    expect(sameAction(a, { ...a, serverId: 2 })).toBe(false);
    expect(sameAction({ kind: "toggleMute" }, { kind: "toggleMute" })).toBe(true);
    expect(sameAction({ kind: "toggleMute" }, { kind: "toggleDeafen" })).toBe(false);
  });

  it("recognises text fields as typing targets", () => {
    const text = document.createElement("input");
    const box = document.createElement("input");
    box.type = "checkbox";
    expect(typingTarget(text)).toBe(true);
    expect(typingTarget(document.createElement("textarea"))).toBe(true);
    expect(typingTarget(box)).toBe(false);
    expect(typingTarget(document.createElement("button"))).toBe(false);
    expect(typingTarget(null)).toBe(false);
  });
});
