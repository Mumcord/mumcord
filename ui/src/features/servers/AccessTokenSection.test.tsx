import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PreferencesProvider } from "../../app/PreferencesProvider";
import type { MockApi, SavedServer } from "../../api";
import { axeViolations } from "../../test/axe";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import { ServerDialog } from "./ServerDialog";

let api: MockApi;

beforeEach(stubDialog);
afterEach(resetAll);

async function openTokens(onClose = vi.fn()): Promise<SavedServer> {
  api = await connectedMock();
  const server = (await api.serversList()).find((s) => s.id === 1);
  if (!server) throw new Error("seed server missing");
  render(
    <PreferencesProvider>
      <ServerDialog server={server} link={null} identityName="You" onClose={onClose} />
    </PreferencesProvider>,
  );
  fireEvent.click(screen.getByRole("tab", { name: "Passwords & tokens" }));
  return server;
}

const startAdding = () => {
  fireEvent.click(screen.getByRole("button", { name: "Add an access token" }));
  return screen.getByLabelText("New access token");
};

const typeToken = (token: string, label = "") => {
  const field = startAdding();
  fireEvent.change(field, { target: { value: token } });
  if (label !== "") {
    fireEvent.change(screen.getByLabelText("Name (optional)"), { target: { value: label } });
  }
  return field;
};

const tokenList = () => screen.findByRole("list", { name: "Access tokens" });

describe("access tokens in the edit-server dialog (issue #870)", () => {
  it("explains tokens while there are none", async () => {
    await openTokens();
    expect(await screen.findByText(/No access tokens yet/)).toBeInTheDocument();
    expect(screen.getByText("Where do I get a token?")).toBeInTheDocument();
    expect(await axeViolations(screen.getByRole("dialog"))).toEqual([]);
  });

  it("adds a labelled token masked and stores it on save", async () => {
    const onClose = vi.fn();
    await openTokens(onClose);
    const field = typeToken("mod-9f3k-2024", "Moderator");
    expect(field).toHaveFocus();
    expect(field).toHaveAttribute("type", "password");
    fireEvent.click(screen.getByRole("button", { name: "Add" }));

    const list = await tokenList();
    expect(list).toHaveTextContent("Moderator ••••••••");
    expect(list).toHaveTextContent("Added when you save");
    expect(list).not.toHaveTextContent("mod-9f3k-2024");
    expect(screen.getByRole("button", { name: "Add an access token" })).toHaveFocus();
    expect(await api.channelPasswords(1)).toEqual([]);
    expect(await axeViolations(list)).toEqual([]);

    const spy = vi.spyOn(api, "accessTokenAdd");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(onClose).toHaveBeenCalled();
    });
    expect(spy).toHaveBeenCalledWith(1, "mod-9f3k-2024", "Moderator");
    expect(await api.channelPasswords(1)).toEqual([
      { label: "Moderator", channels: [], lastUsedAt: null },
    ]);
  });

  it("adds with Enter without saving the dialog and sends no label when empty", async () => {
    const onClose = vi.fn();
    await openTokens(onClose);
    const field = typeToken("raid");
    fireEvent.keyDown(field, { key: "Enter" });
    const list = await tokenList();
    expect(within(list).getByText(/Token 1/)).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();

    const spy = vi.spyOn(api, "accessTokenAdd");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(spy).toHaveBeenCalledWith(1, "raid", null);
    });
  });

  it("asks for a token before adding an empty one", async () => {
    await openTokens();
    typeToken("   ");
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Enter a token first.");
    expect(screen.getByLabelText("New access token")).toHaveAttribute("aria-invalid", "true");
  });

  it("refuses a token the server already has or one added in this dialog", async () => {
    await openTokens();
    await api.accessTokenAdd(1, "stored", null);
    typeToken("stored");
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "This token is already in the list.",
    );

    fireEvent.change(screen.getByLabelText("New access token"), { target: { value: "new" } });
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    await tokenList();
    typeToken(" new ");
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "This token is already in the list.",
    );
  });

  it("cancels with Escape without closing the dialog", async () => {
    const onClose = vi.fn();
    await openTokens(onClose);
    const field = typeToken("secret");
    fireEvent.keyDown(field, { key: "Escape" });
    expect(screen.queryByLabelText("New access token")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Add an access token" })).toHaveFocus();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("drops a token removed again before saving", async () => {
    const onClose = vi.fn();
    await openTokens(onClose);
    typeToken("oops");
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    const list = await tokenList();
    fireEvent.click(within(list).getByRole("button", { name: "Remove Token 1" }));
    expect(screen.queryByRole("list", { name: "Access tokens" })).not.toBeInTheDocument();

    const spy = vi.spyOn(api, "accessTokenAdd");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(onClose).toHaveBeenCalled();
    });
    expect(spy).not.toHaveBeenCalled();
  });

  it("shows stored tokens and channel passwords in two groups", async () => {
    api = await connectedMock();
    await api.accessTokenAdd(1, "mod", "Moderator");
    api.mock.lockChannel(2);
    await api.channelJoinWithPassword(1, 2, "secret");
    const server = (await api.serversList()).find((s) => s.id === 1);
    if (!server) throw new Error("seed server missing");
    render(
      <PreferencesProvider>
        <ServerDialog server={server} link={null} identityName="You" onClose={vi.fn()} />
      </PreferencesProvider>,
    );
    fireEvent.click(screen.getByRole("tab", { name: "Passwords & tokens" }));

    const tokens = await tokenList();
    expect(within(tokens).getAllByRole("listitem")).toHaveLength(1);
    expect(tokens).toHaveTextContent("Moderator ••••••••");
    const passwords = screen.getByRole("list", { name: "Channel passwords" });
    expect(within(passwords).getAllByRole("listitem")).toHaveLength(1);
    expect(passwords).toHaveTextContent("Raid ••••••••");
    expect(screen.getByText(/They are also sent as tokens/)).toBeInTheDocument();
  });
});
