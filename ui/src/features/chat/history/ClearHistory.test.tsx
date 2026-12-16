import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { getApi, type Conversation } from "../../../api";
import { useServerState } from "../../channels/serverStore";
import { connectedMock, resetAll } from "../../channels/testUtils";
import { ClearHistory } from "./ClearHistory";

const conversation: Conversation = { kind: "channel", channelId: 1 };

/** Keeps the server store bound, so the dialog knows which server is shown. */
function Bound() {
  useServerState();
  return <ClearHistory conversation={conversation} />;
}

beforeEach(async () => {
  await connectedMock({ bindStore: true });
});

afterEach(() => {
  resetAll();
  vi.restoreAllMocks();
});

describe("ClearHistory", () => {
  it("asks first, and cancelling clears nothing and returns focus to the button", () => {
    const clear = vi.spyOn(getApi(), "historyClear");
    render(<Bound />);
    const opener = screen.getByRole("button", { name: "Clear history" });
    fireEvent.click(opener);
    const dialog = screen.getByRole("alertdialog", { name: "Clear history?" });
    expect(dialog).toHaveAccessibleDescription(/permanently deletes/);
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(opener).toHaveFocus();
    expect(clear).not.toHaveBeenCalled();
  });

  it("confirming clears the conversation of the shown server and closes", async () => {
    const clear = vi.spyOn(getApi(), "historyClear");
    render(<Bound />);
    fireEvent.click(screen.getByRole("button", { name: "Clear history" }));
    const confirm = screen.getAllByRole("button", { name: "Clear history" }).at(-1);
    fireEvent.click(confirm as HTMLElement);
    await waitFor(() => {
      expect(screen.queryByRole("alertdialog")).toBeNull();
    });
    expect(clear).toHaveBeenCalledWith(
      expect.objectContaining({ kind: "conversation", conversation }),
    );
  });

  it("shows an error and stays open when clearing fails", async () => {
    vi.spyOn(getApi(), "historyClear").mockRejectedValue(new Error("db locked"));
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(<Bound />);
    fireEvent.click(screen.getByRole("button", { name: "Clear history" }));
    fireEvent.click(screen.getAllByRole("button", { name: "Clear history" }).at(-1) as HTMLElement);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The history couldn't be cleared. Please try again.",
    );
    expect(screen.getByRole("alertdialog")).toBeInTheDocument();
  });

  it("starts on Cancel, closes with Escape and keeps Tab inside the dialog", () => {
    render(<Bound />);
    fireEvent.click(screen.getByRole("button", { name: "Clear history" }));
    const cancel = screen.getByRole("button", { name: "Cancel" });
    const dialog = screen.getByRole("alertdialog");
    const confirm = screen.getAllByRole("button", { name: "Clear history" }).at(-1) as HTMLElement;
    expect(cancel).toHaveFocus();
    fireEvent.keyDown(dialog, { key: "Tab", shiftKey: true });
    expect(confirm).toHaveFocus();
    fireEvent.keyDown(dialog, { key: "Tab" });
    expect(cancel).toHaveFocus();
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });
});
