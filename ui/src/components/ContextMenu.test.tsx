import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ContextMenu, type MenuItem } from "./ContextMenu";

function setup(
  items: readonly MenuItem[],
  menu = { x: 10, y: 20, opener: null as HTMLElement | null },
) {
  const onClose = vi.fn();
  render(
    <ContextMenu
      menu={menu}
      label="Actions"
      items={items}
      header={<div>About Alice</div>}
      onClose={onClose}
    />,
  );
  return { onClose, menuEl: screen.getByRole("menu", { name: "Actions" }) };
}

const items = (): MenuItem[] => [
  { label: "Copy", onSelect: vi.fn() },
  { label: "Mute", checked: true, onSelect: vi.fn() },
  { label: "Locked", disabled: true, hint: "Not allowed", onSelect: vi.fn() },
  { label: "Delete", danger: true, separatorBefore: true, icon: "M0 0L1 1", onSelect: vi.fn() },
];

describe("ContextMenu", () => {
  it("shows the header, the items and the toggle state, and focuses the first item", () => {
    setup(items());
    expect(screen.getByText("About Alice")).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Copy" })).toHaveFocus();
    expect(screen.getByRole("menuitemcheckbox", { name: "Mute" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    expect(screen.getByRole("separator")).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Locked" })).toHaveAttribute(
      "aria-disabled",
      "true",
    );
  });

  it("walks through the items with the arrows, wrapping around, and Home and End", () => {
    const { menuEl } = setup(items());
    fireEvent.keyDown(menuEl, { key: "ArrowUp" });
    expect(screen.getByRole("menuitem", { name: /Delete/ })).toHaveFocus();
    fireEvent.keyDown(menuEl, { key: "ArrowDown" });
    expect(screen.getByRole("menuitem", { name: "Copy" })).toHaveFocus();
    fireEvent.keyDown(menuEl, { key: "End" });
    expect(screen.getByRole("menuitem", { name: /Delete/ })).toHaveFocus();
    fireEvent.keyDown(menuEl, { key: "Home" });
    expect(screen.getByRole("menuitem", { name: "Copy" })).toHaveFocus();
  });

  it("closes with Escape or Tab and gives the focus back to the opener", () => {
    const opener = document.createElement("button");
    document.body.append(opener);
    const { menuEl, onClose } = setup(items(), { x: 0, y: 0, opener });
    fireEvent.keyDown(menuEl, { key: "Escape" });
    expect(onClose).toHaveBeenCalledOnce();
    expect(opener).toHaveFocus();
    fireEvent.keyDown(menuEl, { key: "Tab" });
    expect(onClose).toHaveBeenCalledTimes(2);
    opener.remove();
  });

  it("leaves other keys alone", () => {
    const { menuEl, onClose } = setup(items());
    expect(fireEvent.keyDown(menuEl, { key: "a" })).toBe(true);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("runs the chosen item and closes, but not a disabled one", () => {
    const list = items();
    const { onClose } = setup(list);
    fireEvent.click(screen.getByRole("menuitem", { name: "Locked" }));
    expect(list[2]?.onSelect).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("menuitem", { name: "Copy" }));
    expect(list[0]?.onSelect).toHaveBeenCalledOnce();
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("closes on a press outside, on losing the window focus and on resize", () => {
    const { onClose, menuEl } = setup(items());
    fireEvent.pointerDown(menuEl);
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.pointerDown(document.body);
    fireEvent.blur(window);
    fireEvent(window, new Event("resize"));
    expect(onClose).toHaveBeenCalledTimes(3);
  });

  it("keeps the page selection while the menu takes the focus", () => {
    const text = document.createElement("p");
    text.textContent = "selected words";
    document.body.append(text);
    const range = document.createRange();
    range.selectNodeContents(text);
    window.getSelection()?.removeAllRanges();
    window.getSelection()?.addRange(range);
    const list = items();
    setup(list);
    fireEvent.click(screen.getByRole("menuitem", { name: "Copy" }));
    expect(window.getSelection()?.toString()).toBe("selected words");
    text.remove();
  });
});
