import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, describe, expect, it } from "vitest";
import { applyLanguage } from "../../i18n";
import { axeViolations } from "../../test/axe";
import { connectedMock, resetAll } from "../channels/testUtils";
import { Composer } from "./Composer";

const LIMITS = { text: 5000, image: 100_000, allowHtml: true };

async function renderComposer() {
  await act(async () => {
    await connectedMock();
  });
  render(
    <main>
      <Composer
        target={{ kind: "channel", channelId: 1 }}
        conversation={{ kind: "channel", channelId: 1 }}
        limits={LIMITS}
        label="Message #Lobby"
        blockedReason={null}
      />
    </main>,
  );
  return screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Message #Lobby" });
}

function typeAtEnd(input: HTMLTextAreaElement, text: string) {
  input.focus();
  fireEvent.change(input, { target: { value: text, selectionStart: text.length } });
  input.setSelectionRange(text.length, text.length);
  fireEvent.select(input);
}

beforeAll(async () => {
  await applyLanguage("en");
});

afterEach(() => {
  resetAll();
});

describe("Composer emoji (spec 27)", () => {
  it("opens the picker, inserts with Enter and returns focus to the field", async () => {
    const input = await renderComposer();
    fireEvent.click(screen.getByRole("button", { name: "Emoji" }));
    const picker = screen.getByRole("dialog", { name: "Emoji" });
    expect(within(picker).getByRole("searchbox", { name: "Search emoji" })).toBeInTheDocument();
    expect(within(picker).getAllByRole("tab").length).toBe(9); // no "Recently used" yet
    const first = within(picker).getByRole("gridcell", { name: "grinning face" });
    await waitFor(() => {
      expect(first).toHaveFocus();
    });
    fireEvent.keyDown(first, { key: "Enter" });
    expect(input.value).toBe("😀");
    expect(screen.queryByRole("dialog", { name: "Emoji" })).toBeNull();
    await waitFor(() => {
      expect(input).toHaveFocus();
    });
    expect(await axeViolations(document.body)).toEqual([]);
  });

  it("searches and shows no results", async () => {
    await renderComposer();
    fireEvent.click(screen.getByRole("button", { name: "Emoji" }));
    const search = screen.getByRole("searchbox", { name: "Search emoji" });
    fireEvent.change(search, { target: { value: "party" } });
    expect(screen.getByRole("gridcell", { name: "party popper" })).toBeInTheDocument();
    fireEvent.change(search, { target: { value: "xyzzy" } });
    expect(screen.getAllByText("No emoji found").length).toBeGreaterThan(0);
  });

  it("suggests emoji after a colon and inserts the character", async () => {
    const input = await renderComposer();
    typeAtEnd(input, "Nice work :t");
    expect(screen.queryByRole("listbox")).toBeNull();
    typeAtEnd(input, ":thu");
    const list = screen.getByRole("listbox", { name: "Emoji matching :thu" });
    expect(within(list).getAllByRole("option").length).toBeLessThanOrEqual(5);
    // The keys are read with the list but not shown (issue #1106).
    const keys = "↑↓ choose · Tab or Enter insert · Esc close";
    expect(list).toHaveAccessibleDescription(keys);
    expect(screen.getByText(keys)).toHaveClass("visually-hidden");
    fireEvent.keyDown(input, { key: "Tab" });
    expect(input.value).toBe("👍");
  });

  it("keeps the list closed after Esc until the next colon", async () => {
    const input = await renderComposer();
    typeAtEnd(input, ":thu");
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(input.value).toBe(":thu");
    typeAtEnd(input, ":thum");
    expect(screen.queryByRole("listbox")).toBeNull();
    // The field is emptied and a new `:` typed at the same place: the list opens again.
    typeAtEnd(input, "");
    typeAtEnd(input, ":thu");
    expect(screen.getByRole("listbox", { name: "Emoji matching :thu" })).toBeTruthy();
  });

  it("turns a complete shortcode into its emoji", async () => {
    const input = await renderComposer();
    typeAtEnd(input, "ok :+1:");
    expect(input.value).toBe("ok 👍");
  });
});
