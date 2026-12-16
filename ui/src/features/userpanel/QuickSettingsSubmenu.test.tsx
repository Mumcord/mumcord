import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi } from "../../api";
import { PreferencesProvider } from "../../app/PreferencesProvider";
import { applyLanguage } from "../../i18n";
import { QuickSettings } from "./QuickSettings";
import { GRACE_TIME, HOVER_DELAY, insideTriangle } from "./useSubmenus";

// Quick settings groups open to the side as submenus (#1119): mouse, keyboard and edge placement.

const ROW = { left: 20, right: 420, top: 400, bottom: 440 };
const PANEL = { width: 352, height: 300 };

function rect({ left, top, right, bottom }: typeof ROW): DOMRect {
  return {
    left,
    top,
    right,
    bottom,
    x: left,
    y: top,
    width: right - left,
    height: bottom - top,
    toJSON: () => ({}),
  };
}

/** Lays every row out at `row` and a submenu at its own style position, `PANEL` in size. */
function layout(row: typeof ROW) {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (
    this: HTMLElement,
  ) {
    if (!this.classList.contains("quick-settings__submenu")) return rect(row);
    const left = parseFloat(this.style.left);
    const top = parseFloat(this.style.top);
    return rect({ left, top, right: left + PANEL.width, bottom: top + PANEL.height });
  });
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(PANEL.width);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(PANEL.height);
}

/** A pointer move over `target`; jsdom has no PointerEvent, so a mouse event carries the type. */
function move(target: Element, x: number, y: number, pointerType = "mouse") {
  const event = new MouseEvent("pointermove", { bubbles: true, clientX: x, clientY: y });
  Object.defineProperty(event, "pointerType", { value: pointerType });
  act(() => {
    target.dispatchEvent(event);
  });
}

const pause = (ms: number) =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });

beforeEach(async () => {
  await applyLanguage("en");
  setApi(createMockApi());
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1000 });
  Object.defineProperty(window, "innerHeight", { configurable: true, value: 800 });
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

async function open() {
  render(
    <PreferencesProvider>
      <QuickSettings
        menu={{ x: 0, y: 0, opener: null }}
        account={{
          connected: false,
          registered: false,
          canRegister: false,
          onEditProfile: vi.fn(),
          onRegister: vi.fn(),
        }}
        onClose={vi.fn()}
        onOpenSettings={vi.fn()}
      />
    </PreferencesProvider>,
  );
  const beta = await screen.findByRole("menuitem", { name: "Beta" });
  const sharing = screen.getByRole("menuitem", { name: "Sharing" });
  return { beta, sharing };
}

const submenu = (name: string) => screen.queryByRole("menu", { name });

describe("insideTriangle", () => {
  const a = { x: 0, y: 0 };
  const b = { x: 10, y: -10 };
  const c = { x: 10, y: 10 };

  it("finds points inside and on the edges, in either winding", () => {
    expect(insideTriangle({ x: 5, y: 0 }, a, b, c)).toBe(true);
    expect(insideTriangle({ x: 5, y: 0 }, a, c, b)).toBe(true);
    expect(insideTriangle({ x: 10, y: 0 }, a, b, c)).toBe(true);
  });

  it("rejects points outside", () => {
    expect(insideTriangle({ x: -1, y: 0 }, a, b, c)).toBe(false);
    expect(insideTriangle({ x: 5, y: 8 }, a, b, c)).toBe(false);
  });
});

describe("placement", () => {
  it("opens right of the group row, its last row level with the group", async () => {
    layout(ROW);
    const { sharing } = await open();
    fireEvent.click(sharing);
    const panel = submenu("Sharing");
    expect(panel).toHaveAttribute("data-side", "right");
    // 12 px right of the row; its bottom 9 px (padding and border) below the row's bottom.
    expect(panel?.style.left).toBe(`${String(ROW.right + 12)}px`);
    expect(panel?.style.top).toBe(`${String(ROW.bottom + 9 - PANEL.height)}px`);
  });

  it("flips left near the right window edge", async () => {
    const edge = { left: 600, right: 980, top: 400, bottom: 440 };
    layout(edge);
    const { beta } = await open();
    fireEvent.click(beta);
    const panel = submenu("Beta");
    expect(panel).toHaveAttribute("data-side", "left");
    expect(panel?.style.left).toBe(`${String(edge.left - 12 - PANEL.width)}px`);
  });

  it("is not part of the main menu's rows, so the menu keeps its height", async () => {
    layout(ROW);
    const { sharing } = await open();
    const menu = screen.getByRole("menu", { name: "Quick settings" });
    const rows = () =>
      [...menu.querySelectorAll(".quick-settings__row")].filter(
        (row) => row.closest(".quick-settings__submenu") === null,
      ).length;
    const before = rows();
    fireEvent.click(sharing);
    expect(rows()).toBe(before);
    expect(submenu("Sharing")).toHaveClass("quick-settings__submenu");
  });
});

describe("pointer", () => {
  it("opens a group after a short hover and closes it on another row", async () => {
    layout(ROW);
    const { beta } = await open();
    move(beta, 100, 420);
    expect(submenu("Beta")).toBeNull();
    await waitFor(() => {
      expect(submenu("Beta")).not.toBeNull();
    });
    const theme = screen.getByRole("menuitemradio", { name: "Dark" });
    move(theme, 100, 200);
    expect(submenu("Beta")).not.toBeNull();
    await waitFor(() => {
      expect(submenu("Beta")).toBeNull();
    });
  });

  it("does not open when the pointer only passes over the group", async () => {
    layout(ROW);
    const { beta } = await open();
    move(beta, 100, 420);
    move(screen.getByRole("menuitemradio", { name: "Dark" }), 100, 200);
    await pause(HOVER_DELAY + 50);
    expect(submenu("Beta")).toBeNull();
  });

  it("keeps the submenu open on a diagonal way across another group", async () => {
    layout(ROW);
    const { beta, sharing } = await open();
    fireEvent.click(beta);
    const panel = submenu("Beta");
    if (panel === null) throw new Error("no Beta submenu");
    move(beta, 400, 420);
    // Up and right towards the submenu, over the Sharing row.
    move(sharing, 410, 380);
    await pause(HOVER_DELAY + 50);
    expect(submenu("Beta")).not.toBeNull();
    expect(submenu("Sharing")).toBeNull();
    move(panel, 440, 380);
    await pause(GRACE_TIME);
    expect(submenu("Beta")).not.toBeNull();
  });

  it("switches groups when the pointer leaves the way to the submenu", async () => {
    layout(ROW);
    const { beta, sharing } = await open();
    fireEvent.click(beta);
    move(beta, 400, 420);
    move(sharing, 100, 380);
    await waitFor(() => {
      expect(submenu("Sharing")).not.toBeNull();
    });
    expect(submenu("Beta")).toBeNull();
  });

  it("decides once a diagonal move stops short of the submenu", async () => {
    layout(ROW);
    const { beta, sharing } = await open();
    fireEvent.click(beta);
    move(beta, 400, 420);
    move(sharing, 410, 380);
    await waitFor(
      () => {
        expect(submenu("Sharing")).not.toBeNull();
      },
      { timeout: GRACE_TIME + 500 },
    );
  });

  it("ignores touch, where a tap opens the group", async () => {
    layout(ROW);
    const { beta } = await open();
    move(beta, 100, 420, "touch");
    await pause(HOVER_DELAY + 50);
    expect(submenu("Beta")).toBeNull();
  });

  it("hands the focus back to the group row when the pointer closes its submenu", async () => {
    layout(ROW);
    const { beta } = await open();
    // The menu focuses its first item once the settings load; let that happen first.
    await waitFor(() => {
      expect(document.activeElement).toHaveAttribute("role", "menuitemcheckbox");
    });
    beta.focus();
    fireEvent.keyDown(beta, { key: "ArrowRight" });
    await waitFor(() => {
      expect(submenu("Beta")).toContainElement(document.activeElement as HTMLElement);
    });
    move(screen.getByRole("menuitemradio", { name: "Dark" }), 100, 200);
    await waitFor(() => {
      expect(submenu("Beta")).toBeNull();
    });
    expect(beta).toHaveFocus();
  });
});
