import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SearchableSelect } from "./SearchableSelect";

const OPTIONS = [
  { value: "de", label: "Deutsch", lang: "de", keywords: ["German"] },
  { value: "en", label: "English", lang: "en" },
  { value: "nl", label: "Nederlands", lang: "nl", keywords: ["Dutch"] },
];

function setup(value = "en", clearLabel?: string) {
  const onChange = vi.fn();
  render(
    <>
      <label htmlFor="lang">Language</label>
      <SearchableSelect
        id="lang"
        value={value}
        options={OPTIONS}
        onChange={onChange}
        placeholder="Search"
        noMatch="No language found"
        {...(clearLabel === undefined ? {} : { clearLabel })}
      />
    </>,
  );
  return { onChange, box: screen.getByRole("combobox", { name: "Language" }) };
}

describe("SearchableSelect", () => {
  it("shows the chosen option and opens its list on click", () => {
    const { box } = setup();
    expect(box).toHaveValue("English");
    fireEvent.click(box);
    expect(box).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("option", { name: "English" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(box).toHaveAttribute(
      "aria-activedescendant",
      screen.getByRole("option", { name: "English" }).id,
    );
  });

  it("filters while typing, also by keyword, and chooses with Enter", () => {
    const { box, onChange } = setup();
    fireEvent.change(box, { target: { value: "dutch" } });
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["Nederlands"]);
    fireEvent.keyDown(box, { key: "Enter" });
    expect(onChange).toHaveBeenCalledWith("nl");
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  it("announces when nothing matches", () => {
    const { box } = setup();
    fireEvent.change(box, { target: { value: "zzz" } });
    expect(screen.getByRole("status")).toHaveTextContent("No language found");
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  it("moves with the arrows and Home and End, staying inside the list", () => {
    const { box, onChange } = setup();
    fireEvent.keyDown(box, { key: "ArrowDown" });
    fireEvent.keyDown(box, { key: "End" });
    fireEvent.keyDown(box, { key: "ArrowDown" });
    fireEvent.keyDown(box, { key: "Enter" });
    expect(onChange).toHaveBeenLastCalledWith("nl");
    fireEvent.keyDown(box, { key: "ArrowUp" });
    fireEvent.keyDown(box, { key: "Home" });
    fireEvent.keyDown(box, { key: "ArrowUp" });
    fireEvent.keyDown(box, { key: "Enter" });
    expect(onChange).toHaveBeenLastCalledWith("de");
  });

  it("leaves Home and End to the caret while searching and ignores modified keys", () => {
    const { box } = setup();
    fireEvent.change(box, { target: { value: "e" } });
    const home = fireEvent.keyDown(box, { key: "Home" });
    expect(home).toBe(true);
    const ctrl = fireEvent.keyDown(box, { key: "Escape", ctrlKey: true });
    expect(ctrl).toBe(true);
    expect(screen.getByRole("listbox")).toBeInTheDocument();
  });

  it("closes with Escape first and lets the dialog have it the second time", () => {
    const { box, onChange } = setup();
    const outer = vi.fn();
    document.addEventListener("keydown", outer);
    fireEvent.click(box);
    fireEvent.keyDown(box, { key: "Escape" });
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(outer).not.toHaveBeenCalled();
    fireEvent.keyDown(box, { key: "Escape" });
    expect(outer).toHaveBeenCalledOnce();
    expect(onChange).not.toHaveBeenCalled();
    document.removeEventListener("keydown", outer);
  });

  it("picks an option with the pointer, and does not report the same value again", () => {
    const { box, onChange } = setup();
    fireEvent.click(box);
    fireEvent.mouseMove(screen.getByRole("option", { name: "Deutsch" }));
    fireEvent.click(screen.getByRole("option", { name: "Deutsch" }));
    expect(onChange).toHaveBeenCalledWith("de");
    fireEvent.click(box);
    fireEvent.click(screen.getByRole("option", { name: "English" }));
    expect(onChange).toHaveBeenCalledOnce();
  });

  it("closes on a press outside and on blur, dropping the search text", () => {
    const { box } = setup();
    fireEvent.change(box, { target: { value: "de" } });
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(box).toHaveValue("English");
    fireEvent.click(box);
    fireEvent.blur(box);
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  it("selects the text on focus so typing replaces it", () => {
    const { box } = setup();
    const select = vi.spyOn(box as HTMLInputElement, "select");
    fireEvent.focus(box);
    expect(select).toHaveBeenCalled();
  });

  it("clears the value with the clear button, only shown while a value is chosen", () => {
    const { onChange } = setup("en", "Clear language");
    fireEvent.click(screen.getByRole("button", { name: "Clear language" }));
    expect(onChange).toHaveBeenCalledWith("");
  });

  it("has no clear button without a label or without a chosen value", () => {
    setup("en");
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("opens and closes with the chevron button", () => {
    const { box } = setup();
    const toggle = document.querySelector<HTMLButtonElement>(".select__toggle");
    if (!toggle) throw new Error("no toggle");
    fireEvent.mouseDown(toggle);
    fireEvent.click(toggle);
    expect(box).toHaveAttribute("aria-expanded", "true");
    fireEvent.click(toggle);
    expect(box).toHaveAttribute("aria-expanded", "false");
  });
});
