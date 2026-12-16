import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Disclosure } from "./Disclosure";

describe("Disclosure", () => {
  it("starts collapsed with its hint and shows the content on click", () => {
    render(
      <Disclosure title="Advanced" hint="Off">
        <p>Secret options</p>
      </Disclosure>,
    );
    const toggle = screen.getByRole("button", { name: /Advanced/ });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByText("Off")).toBeInTheDocument();
    expect(screen.queryByText("Secret options")).toBeNull();
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Secret options")).toBeInTheDocument();
    expect(screen.queryByText("Off")).toBeNull();
    fireEvent.click(toggle);
    expect(screen.queryByText("Secret options")).toBeNull();
  });
});
