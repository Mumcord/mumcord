import { describe, expect, it } from "vitest";
import type { MumblePlugin } from "../../api";
import { forwardable, isTextField, keyListenerNames } from "./pluginKeys";

function element(html: string): HTMLElement {
  const host = document.createElement("div");
  host.innerHTML = html;
  const first = host.firstElementChild;
  if (!(first instanceof HTMLElement)) throw new Error("no element");
  return first;
}

describe("isTextField (FR-19.105)", () => {
  it("treats every text-like input as a text field", () => {
    for (const type of ["text", "password", "search", "email", "url", "tel", "number", "date"]) {
      expect(isTextField(element(`<input type="${type}">`)), type).toBe(true);
    }
    expect(isTextField(element("<input>"))).toBe(true);
  });

  it("lets keys on controls without typed text through", () => {
    for (const type of [
      "checkbox",
      "radio",
      "button",
      "submit",
      "reset",
      "range",
      "color",
      "file",
      "image",
    ]) {
      expect(isTextField(element(`<input type="${type}">`)), type).toBe(false);
    }
    expect(isTextField(element("<button>Join</button>"))).toBe(false);
    expect(isTextField(element("<div tabindex='0'></div>"))).toBe(false);
    expect(isTextField(null)).toBe(false);
    expect(isTextField(window)).toBe(false);
  });

  it("treats textareas, selects and editable content as text fields", () => {
    expect(isTextField(element("<textarea></textarea>"))).toBe(true);
    expect(isTextField(element("<select><option>a</option></select>"))).toBe(true);
    expect(isTextField(element("<div contenteditable='true'></div>"))).toBe(true);
    const inner = element("<div contenteditable><p><b>x</b></p></div>").querySelector("b");
    expect(isTextField(inner)).toBe(true);
    expect(isTextField(element("<div contenteditable='false'></div>"))).toBe(false);
  });
});

describe("forwardable", () => {
  const key = (init: KeyboardEventInit, target: EventTarget = document.body) => {
    const event = new KeyboardEvent("keydown", init);
    Object.defineProperty(event, "target", { value: target });
    return event;
  };

  it("skips auto-repeats, compositions and text fields", () => {
    expect(forwardable(key({ key: "a" }))).toBe(true);
    expect(forwardable(key({ key: "a", repeat: true }))).toBe(false);
    expect(forwardable(key({ key: "a", isComposing: true }))).toBe(false);
    expect(forwardable(key({ key: "a" }, element("<input type='password'>")))).toBe(false);
  });
});

describe("keyListenerNames (FR-19.107)", () => {
  const plugin = (id: string, status: MumblePlugin["status"], keyboard: boolean) =>
    ({
      id,
      reportedName: id.toUpperCase(),
      bundleName: null,
      fileName: `${id}.so`,
      status,
      permissions: { act: false, messages: false, keyboard, positional: false, audio: false },
    }) as MumblePlugin;

  it("names only running plugins with the Keyboard switch on", () => {
    expect(
      keyListenerNames([
        plugin("a", "running", true),
        plugin("b", "running", false),
        plugin("c", "off", true),
        plugin("d", "starting", true),
        plugin("e", "running", true),
      ]),
    ).toEqual(["A", "E"]);
  });
});
