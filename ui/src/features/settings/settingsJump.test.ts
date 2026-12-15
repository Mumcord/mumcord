import { describe, expect, it } from "vitest";
import { findTarget, revealFolds } from "./settingsJump";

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

describe("revealFolds", () => {
  it("opens every closed fold around the control, and nothing else (#1117)", () => {
    const panel = document.createElement("div");
    panel.innerHTML = `
      <details id="outer"><summary>Advanced</summary>
        <details id="inner"><summary>More</summary><button>Target</button></details>
      </details>
      <details id="other"><summary>Other</summary></details>`;
    const button = panel.querySelector("button");
    if (!button) throw new Error("no button");
    revealFolds(button);
    expect(panel.querySelector("#outer")).toHaveAttribute("open");
    expect(panel.querySelector("#inner")).toHaveAttribute("open");
    expect(panel.querySelector("#other")).not.toHaveAttribute("open");
  });
});
