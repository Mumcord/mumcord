import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { createMockApi, setApi } from "../../api";
import "../../i18n";
import { EmojiButton } from "./EmojiButton";

function setup(disabled = false) {
  setApi(createMockApi({ seed: "ready" }));
  const onInsert = vi.fn();
  const onClosed = vi.fn();
  render(
    <>
      <p>outside</p>
      <EmojiButton disabled={disabled} onInsert={onInsert} onClosed={onClosed} />
    </>,
  );
  return { onInsert, onClosed, button: screen.getByRole("button", { name: "Emoji" }) };
}

describe("EmojiButton", () => {
  it("opens the picker and closes it after picking, handing focus back", () => {
    const { button, onInsert, onClosed } = setup();
    fireEvent.click(button);
    expect(button).toHaveAttribute("aria-expanded", "true");
    fireEvent.click(screen.getAllByRole("gridcell")[0] as HTMLElement);
    expect(onInsert).toHaveBeenCalledWith(expect.any(String), false);
    expect(onClosed).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("stays open for Shift+click so several emoji can be added", () => {
    const { button, onInsert, onClosed } = setup();
    fireEvent.click(button);
    fireEvent.click(screen.getAllByRole("gridcell")[0] as HTMLElement, { shiftKey: true });
    expect(onInsert).toHaveBeenCalledWith(expect.any(String), true);
    expect(onClosed).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });

  it("closes on Escape and on a click outside", () => {
    const { button, onClosed } = setup();
    fireEvent.click(button);
    fireEvent.keyDown(screen.getByRole("searchbox"), { key: "Escape" });
    expect(onClosed).toHaveBeenCalledTimes(1);
    fireEvent.click(button);
    fireEvent.pointerDown(screen.getByText("outside"));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("toggles with its own button", () => {
    const { button } = setup();
    fireEvent.click(button);
    fireEvent.click(button);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("cannot be used while disabled", () => {
    const { button } = setup(true);
    expect(button).toBeDisabled();
  });
});
