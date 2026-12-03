import { render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ServerMenu } from "./ServerMenu";

afterEach(() => {
  vi.restoreAllMocks();
});

describe("ServerMenu position", () => {
  it("moves a menu opened near the window's edge back inside the window", () => {
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(480);
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(260);
    vi.stubGlobal("innerHeight", 720);
    vi.stubGlobal("innerWidth", 1180);
    const items = [{ id: "a", label: "First", onSelect: () => undefined }];
    const { rerender } = render(
      <ServerMenu label="Menu" items={items} position={{ x: 1100, y: 288 }} onClose={vi.fn()} />,
    );
    const menu = screen.getByRole("menu", { name: "Menu" });
    // 8 px stay free at the bottom and at the right.
    expect(menu.style.top).toBe("232px");
    expect(menu.style.left).toBe("912px");

    rerender(
      <ServerMenu label="Menu" items={items} position={{ x: 40, y: 100 }} onClose={vi.fn()} />,
    );
    expect(menu.style.top).toBe("100px");
    expect(menu.style.left).toBe("40px");
    vi.unstubAllGlobals();
  });
});
