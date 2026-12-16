import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import "../../i18n";
import { searchEmoji } from "./data";
import { EmojiSuggestMenu } from "./EmojiSuggestMenu";

describe("EmojiSuggestMenu", () => {
  const hits = searchEmoji("part", "en", 5);

  it("lists the matches with the typed part highlighted and picks on click", () => {
    const onPick = vi.fn();
    const { container } = render(
      <EmojiSuggestMenu id="s" query="part" hits={hits} active={1} tone={0} onPick={onPick} />,
    );
    expect(screen.getByRole("listbox")).toHaveAccessibleName("Emoji matching :part");
    const options = screen.getAllByRole("option");
    expect(options).toHaveLength(hits.length);
    expect(options[1]).toHaveAttribute("aria-selected", "true");
    expect(options[0]).toHaveAttribute("aria-selected", "false");
    expect(container.querySelector("mark")?.textContent.toLowerCase()).toBe("part");
    // Mouse down must not steal the focus from the message field.
    expect(fireEvent.mouseDown(options[0] as HTMLElement)).toBe(false);
    fireEvent.click(options[0] as HTMLElement);
    expect(onPick).toHaveBeenCalledWith(hits[0]);
  });

  it("applies the skin tone to emoji that support one", () => {
    const wave = searchEmoji("waving_hand", "en", 1);
    const { container } = render(
      <EmojiSuggestMenu id="s" query="waving" hits={wave} active={0} tone={3} onPick={vi.fn()} />,
    );
    expect(container.querySelector("img.emoji")?.getAttribute("data-emoji")).toContain("\u{1F3FD}");
  });
});
