import { act, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { describe, expect, it } from "vitest";
import { useKeepMenuFocus } from "./menuFocus";

function Menu({ items }: { items: string[] }) {
  const ref = useRef<HTMLDivElement>(null);
  useKeepMenuFocus(ref, "button");
  return (
    <div ref={ref}>
      {items.map((item) => (
        <button key={item}>{item}</button>
      ))}
    </div>
  );
}

describe("useKeepMenuFocus", () => {
  it("moves the focus to the next item when the focused one disappears", () => {
    const { rerender } = render(<Menu items={["a", "b", "c"]} />);
    act(() => {
      screen.getByRole("button", { name: "b" }).focus();
    });
    rerender(<Menu items={["a", "c"]} />);
    expect(screen.getByRole("button", { name: "c" })).toHaveFocus();
  });

  it("moves it to the previous item when the last one disappears", () => {
    const { rerender } = render(<Menu items={["a", "b", "c"]} />);
    act(() => {
      screen.getByRole("button", { name: "c" }).focus();
    });
    rerender(<Menu items={["a", "b"]} />);
    expect(screen.getByRole("button", { name: "b" })).toHaveFocus();
  });

  it("leaves focus alone when it moved elsewhere on purpose", () => {
    const { rerender } = render(
      <>
        <input aria-label="other" />
        <Menu items={["a", "b"]} />
      </>,
    );
    act(() => {
      screen.getByRole("button", { name: "b" }).focus();
    });
    act(() => {
      screen.getByLabelText("other").focus();
    });
    rerender(
      <>
        <input aria-label="other" />
        <Menu items={["a"]} />
      </>,
    );
    expect(screen.getByLabelText("other")).toHaveFocus();
  });
});
