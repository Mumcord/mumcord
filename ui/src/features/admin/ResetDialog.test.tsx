import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MockApi } from "../../api";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import { closePersonAction, openPersonAction, resetPersonAction } from "./personActionStore";
import { PersonActionHost } from "./PersonActionHost";

let api: MockApi;
const CARLA = 4;

beforeEach(async () => {
  api = await connectedMock({ bindStore: true });
  stubDialog();
  resetPersonAction();
});

afterEach(() => {
  closePersonAction();
  resetPersonAction();
  vi.restoreAllMocks();
  resetAll();
});

async function open(mode: "resetComment" | "resetAvatar", title: string): Promise<HTMLElement> {
  act(() => {
    openPersonAction(1, CARLA, "Carla", "Raid", mode);
  });
  render(<PersonActionHost />);
  return await screen.findByRole("alertdialog", { name: new RegExp(title) });
}

describe("the reset dialogs", () => {
  it("asks before resetting a comment, then clears it and closes", async () => {
    const moderate = vi.spyOn(api, "personModerate");
    const dialog = await open("resetComment", "Reset Carla's comment\\?");
    expect(
      within(dialog).getByText("It is cleared for everyone. They can set a new one."),
    ).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: "Reset" }));
    await waitFor(() => {
      expect(screen.queryByRole("alertdialog")).toBeNull();
    });
    expect(moderate).toHaveBeenCalledWith(1, CARLA, { kind: "resetComment" });
  });

  it("resets the avatar with its own action", async () => {
    const moderate = vi.spyOn(api, "personModerate");
    const dialog = await open("resetAvatar", "Reset Carla's avatar\\?");
    fireEvent.click(within(dialog).getByRole("button", { name: "Reset" }));
    await waitFor(() => {
      expect(moderate).toHaveBeenCalledWith(1, CARLA, { kind: "resetAvatar" });
    });
  });

  it("keeps the dialog open and says so when the server cannot be reached", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "personModerate").mockRejectedValueOnce(new Error("offline"));
    const dialog = await open("resetComment", "Reset Carla's comment\\?");
    fireEvent.click(within(dialog).getByRole("button", { name: "Reset" }));
    expect(await within(dialog).findByRole("alert")).toHaveTextContent("could not be reached");
  });

  it("closes on Cancel without resetting", async () => {
    const moderate = vi.spyOn(api, "personModerate");
    const dialog = await open("resetComment", "Reset Carla's comment\\?");
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(moderate).not.toHaveBeenCalled();
  });
});
