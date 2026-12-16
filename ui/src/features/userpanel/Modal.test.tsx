import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { Modal } from "./Modal";

/** A form whose Save button is replaced by other content, like a plugin's setup turning into its player. */
function SetupThenPlayer({ onClose }: { onClose: () => void }) {
  const [saved, setSaved] = useState(false);
  return (
    <Modal title="Configure bot" onClose={onClose} closeLabel="Close">
      {saved ? (
        <p>Nothing is playing</p>
      ) : (
        <button
          type="button"
          onClick={() => {
            setSaved(true);
          }}
        >
          Save
        </button>
      )}
    </Modal>
  );
}

describe("Modal", () => {
  it("keeps the focus in the dialog when the focused control goes away, so Escape still closes it", async () => {
    const onClose = vi.fn();
    render(<SetupThenPlayer onClose={onClose} />);
    const save = screen.getByRole("button", { name: "Save" });
    expect(save).toHaveFocus();
    fireEvent.click(save);
    expect(screen.getByText("Nothing is playing")).toBeInTheDocument();
    const dialog = screen.getByRole("dialog", { name: "Configure bot" });
    await waitFor(() => {
      expect(dialog).toHaveFocus();
    });
    fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("leaves the focus in the text field when the parent re-renders with a new onClose (issue #1051)", () => {
    const firstClose = vi.fn();
    const latestClose = vi.fn();
    const dialog = (onClose: () => void) => (
      <Modal title="Edit profile" onClose={onClose}>
        <button type="button">Choose picture</button>
        <textarea aria-label="Comment" />
      </Modal>
    );
    const { rerender } = render(dialog(firstClose));
    const comment = screen.getByRole("textbox", { name: "Comment" });
    comment.focus();
    rerender(dialog(latestClose));
    expect(comment).toHaveFocus();
    fireEvent.keyDown(comment, { key: "Escape" });
    expect(firstClose).not.toHaveBeenCalled();
    expect(latestClose).toHaveBeenCalledTimes(1);
  });

  it("keeps Tab inside the dialog, wrapping from the last to the first control and back", () => {
    render(
      <Modal title="Edit profile" onClose={vi.fn()}>
        <button type="button">First</button>
        <button type="button">Middle</button>
        <button type="button">Last</button>
      </Modal>,
    );
    const first = screen.getByRole("button", { name: "First" });
    const last = screen.getByRole("button", { name: "Last" });
    expect(first).toHaveFocus();
    expect(fireEvent.keyDown(first, { key: "Tab", shiftKey: true })).toBe(false);
    expect(last).toHaveFocus();
    expect(fireEvent.keyDown(last, { key: "Tab" })).toBe(false);
    expect(first).toHaveFocus();
    // In the middle the browser moves the focus itself.
    const middle = screen.getByRole("button", { name: "Middle" });
    middle.focus();
    expect(fireEvent.keyDown(middle, { key: "Tab" })).toBe(true);
  });
});
