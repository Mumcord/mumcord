import { fireEvent, render, screen } from "@testing-library/react";
import { createRef } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { applyLanguage } from "../../i18n";
import { SettingsSearch } from "./SettingsSearch";

beforeEach(async () => {
  await applyLanguage("en");
});

function setup(query: string) {
  const onQueryChange = vi.fn();
  const onPick = vi.fn();
  const inputRef = createRef<HTMLInputElement>();
  render(
    <SettingsSearch
      query={query}
      onQueryChange={onQueryChange}
      onPick={onPick}
      inputRef={inputRef}
    />,
  );
  return {
    onQueryChange,
    onPick,
    input: screen.getByRole("searchbox", { name: "Search settings" }),
  };
}

const results = () => screen.getByRole("group", { name: "Search results" });

describe("SettingsSearch", () => {
  it("hides the results while the field is empty and reports typing", () => {
    const { onQueryChange, input } = setup("");
    expect(screen.queryByRole("group", { name: "Search results" })).toBeNull();
    fireEvent.change(input, { target: { value: "mic" } });
    expect(onQueryChange).toHaveBeenCalledWith("mic");
  });

  it("says so when nothing matches", () => {
    setup("zzzzqqqq");
    expect(screen.getByText("No settings match “zzzzqqqq”.")).toBeTruthy();
  });

  it("lists matches with the matching text marked and opens the one that is clicked", () => {
    const { onPick } = setup("hotkeys");
    const buttons = results().querySelectorAll("button");
    expect(buttons.length).toBeGreaterThan(0);
    expect(results().querySelector("mark")).not.toBeNull();
    fireEvent.click(buttons[0] as HTMLElement);
    expect(onPick).toHaveBeenCalledTimes(1);
  });

  it("opens the first match on Enter", () => {
    const { onPick, input } = setup("hotkeys");
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onPick).toHaveBeenCalledTimes(1);
  });

  it("clears the query on Escape", () => {
    const { onQueryChange, input } = setup("hotkeys");
    fireEvent.keyDown(input, { key: "Escape" });
    expect(onQueryChange).toHaveBeenCalledWith("");
  });

  it("moves between the results with the arrow keys and back to the field", () => {
    const { input } = setup("hotkeys");
    const buttons = Array.from(results().querySelectorAll("button"));
    const [first, second] = buttons;
    if (first === undefined || second === undefined) throw new Error("needs two results");
    expect(buttons.length).toBeGreaterThan(1);
    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(document.activeElement).toBe(first);
    fireEvent.keyDown(first, { key: "ArrowDown" });
    expect(document.activeElement).toBe(second);
    fireEvent.keyDown(second, { key: "ArrowUp" });
    expect(document.activeElement).toBe(first);
    fireEvent.keyDown(first, { key: "ArrowUp" });
    expect(document.activeElement).toBe(input);
  });

  it("clears the query and returns to the field on Escape in the results", () => {
    const { onQueryChange, input } = setup("hotkeys");
    const first = results().querySelector("button");
    if (first === null) throw new Error("no result");
    fireEvent.keyDown(first, { key: "Escape" });
    expect(onQueryChange).toHaveBeenCalledWith("");
    expect(document.activeElement).toBe(input);
  });
});
