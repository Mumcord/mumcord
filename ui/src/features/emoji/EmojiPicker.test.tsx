import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi } from "../../api";
import "../../i18n";
import { EmojiPicker } from "./EmojiPicker";
import { recordEmojiUse } from "./usage";

const onPick = vi.fn();
const onClose = vi.fn();

function setup(disabled?: (emoji: string) => string | null) {
  setApi(createMockApi({ seed: "ready" }));
  render(
    <EmojiPicker
      onPick={onPick}
      onClose={onClose}
      {...(disabled === undefined ? {} : { disabled })}
    />,
  );
  const search = screen.getByRole("searchbox");
  return { search };
}

function firstCell() {
  return screen.getAllByRole("gridcell")[0] as HTMLElement;
}

describe("EmojiPicker", () => {
  beforeEach(() => {
    onPick.mockReset();
    onClose.mockReset();
  });

  it("picks an emoji by click and keeps the picker open on Shift+click", () => {
    setup();
    const cell = firstCell();
    fireEvent.click(cell);
    expect(onPick).toHaveBeenLastCalledWith(expect.any(String), false);
    fireEvent.click(cell, { shiftKey: true });
    expect(onPick).toHaveBeenLastCalledWith(expect.any(String), true);
  });

  it("moves with the arrow keys and picks the focused emoji with Enter", () => {
    setup();
    const grid = screen.getByRole("grid");
    const second = screen.getAllByRole("gridcell")[1] as HTMLElement;
    fireEvent.keyDown(grid, { key: "ArrowRight" });
    fireEvent.keyDown(grid, { key: "Enter" });
    expect(onPick).toHaveBeenLastCalledWith(second.querySelector("img")?.dataset.emoji, false);
    fireEvent.keyDown(grid, { key: "ArrowLeft" });
    fireEvent.keyDown(grid, { key: "Enter", shiftKey: true });
    expect(onPick).toHaveBeenLastCalledWith(firstCell().querySelector("img")?.dataset.emoji, true);
    for (const key of ["ArrowDown", "ArrowUp", "PageDown", "PageUp", "End", "Home"])
      fireEvent.keyDown(grid, { key });
    expect(screen.getAllByRole("gridcell").length).toBeGreaterThan(0);
  });

  it("searches by name, announces the hit count and lets Enter pick the first result", async () => {
    const { search } = setup();
    fireEvent.change(search, { target: { value: "party popper" } });
    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(/found|result/i);
    });
    fireEvent.keyDown(search, { key: "Enter" });
    expect(onPick).toHaveBeenCalledWith("🎉", false);
  });

  it("shows a message when nothing matches", async () => {
    const { search } = setup();
    fireEvent.change(search, { target: { value: "zzzqqqxxx" } });
    expect((await screen.findAllByText("No emoji found")).length).toBeGreaterThan(0);
    expect(screen.queryAllByRole("gridcell")).toHaveLength(0);
  });

  it("typing a letter in the grid moves it to the search field", () => {
    const { search } = setup();
    fireEvent.keyDown(screen.getByRole("grid"), { key: "p" });
    expect(search).toHaveValue("p");
    expect(search).toHaveFocus();
  });

  it("Escape clears the search first, then closes the picker", async () => {
    const { search } = setup();
    fireEvent.change(search, { target: { value: "cat" } });
    fireEvent.keyDown(search, { key: "Escape" });
    await waitFor(() => {
      expect(search).toHaveValue("");
    });
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.keyDown(search, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("does not pick an emoji the caller disabled and shows the reason", () => {
    setup(() => "Too many reactions");
    const cell = firstCell();
    expect(cell).toHaveAttribute("aria-disabled", "true");
    expect(cell).toHaveAttribute("data-tooltip", "Too many reactions");
    fireEvent.click(cell);
    expect(onPick).not.toHaveBeenCalled();
  });

  it("applies the chosen skin tone to the picked emoji", async () => {
    setup();
    const tones = screen.getAllByRole("radio");
    fireEvent.click(tones[3] as HTMLElement);
    await waitFor(() => {
      expect(tones[3]).toHaveAttribute("aria-checked", "true");
    });
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "thumbs up" } });
    fireEvent.click(await screen.findByRole("gridcell", { name: /thumbs up/i }));
    expect(onPick.mock.lastCall?.[0]).toContain("\u{1F3FD}");
  });

  it("previews the hovered emoji and lists recently used ones first", async () => {
    setApi(createMockApi({ seed: "ready" }));
    recordEmojiUse("\u{1F389}", false);
    render(<EmojiPicker onPick={onPick} onClose={onClose} />);
    expect(await screen.findByRole("tab", { name: /recent/i })).toBeInTheDocument();
    const cell = firstCell();
    expect(cell).toHaveAccessibleName("party popper");
    fireEvent.mouseEnter(cell);
    expect(document.querySelector(".emoji-picker__preview-code")).toHaveTextContent(
      ":party_popper:",
    );
    fireEvent.mouseLeave(cell);
  });

  it("jumps to a category when its tab is clicked", () => {
    setup();
    const tabs = screen.getAllByRole("tab");
    const last = tabs[tabs.length - 1] as HTMLElement;
    fireEvent.click(last);
    expect(screen.getByRole("grid")).toBeInTheDocument();
  });
});
