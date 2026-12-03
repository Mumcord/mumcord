import { describe, expect, it } from "vitest";
import { findTarget } from "./settingsJump";

describe("findTarget", () => {
  it("lands on a row named by data-jump-label, e.g. a hotkey action (FR-25.24)", () => {
    const panel = document.createElement("div");
    panel.innerHTML = `
      <section class="settings-group" data-title="Hotkeys"><h3>Hotkeys</h3>
        <div class="hotkey-row" data-jump-label="Open quick settings"><button>Ctrl+,</button></div>
        <div class="hotkey-row" data-jump-label="Toggle positional audio"><button>Not set</button></div>
      </section>`;
    document.body.append(panel);
    const target = findTarget(panel, "Hotkeys", "Toggle positional audio");
    expect(target?.focus).toHaveTextContent("Not set");
    expect(target?.highlight).toHaveAttribute("data-jump-label", "Toggle positional audio");
    panel.remove();
  });
});
