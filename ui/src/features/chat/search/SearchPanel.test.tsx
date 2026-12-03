import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Conversation } from "../../../api";
import { connectedMock, resetAll } from "../../channels/testUtils";
import { SearchPanel } from "./SearchPanel";

// The mock puts the own user into Lobby; session 2 is another person there.
const LOBBY: Conversation = { kind: "channel", channelId: 1 };

afterEach(() => {
  resetAll();
});

function type(text: string) {
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: text } });
}

describe("SearchPanel", () => {
  it("finds stored messages while typing and highlights the terms", async () => {
    const api = await connectedMock();
    api.mock.receiveMessage(LOBBY, "Pizza night on Friday", 2);
    api.mock.receiveMessage(LOBBY, "Something else", 2);
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={() => {}} />);
    type("pizza");
    const hit = await screen.findByRole("button", { name: /Pizza night on Friday/ });
    expect(hit.querySelector("mark")?.textContent).toBe("Pizza");
    expect(screen.queryByText(/Something else/)).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("No history bot");
  });

  it("sends nothing for a query that is too short", async () => {
    const api = await connectedMock();
    const local = vi.spyOn(api, "historySearchLocal");
    const remote = vi.spyOn(api, "historySearchRemote");
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={() => {}} />);
    type("pi");
    expect(await screen.findByText("Type at least 3 characters.")).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("searchbox"), { key: "Enter" });
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(local).not.toHaveBeenCalled();
    expect(remote).not.toHaveBeenCalled();
  });

  it("asks the history bot only on request and shows its hits with their label", async () => {
    const api = await connectedMock();
    api.mock.offerSearchBot(1, "Mumbot", [
      { senderName: "Ann", body: "old pizza recipe", sentAt: "2026-11-10T10:00:00Z" },
      { senderName: "Ben", body: "nice", sentAt: "2026-11-10T10:01:00Z" },
    ]);
    const remote = vi.spyOn(api, "historySearchRemote");
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={() => {}} />);
    type("pizza");
    const ask = await screen.findByRole("button", { name: "Also search Mumbot's history" });
    expect(remote).not.toHaveBeenCalled();
    fireEvent.click(ask);
    const hit = await screen.findByRole("button", { name: /old pizza recipe/ });
    expect(hit.textContent).toContain("from Mumbot's history");
    fireEvent.click(hit);
    expect(await screen.findByText("nice")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Back to results" }));
    expect(screen.getByRole("button", { name: /old pizza recipe/ })).toBeTruthy();
  });

  it("searches a private chat on this device only", async () => {
    const api = await connectedMock();
    const holders = vi.spyOn(api, "historySearchHolders");
    render(
      <SearchPanel
        serverId={1}
        conversation={{ kind: "private", certHash: "abc" }}
        onClose={() => {}}
      />,
    );
    type("pizza");
    await waitFor(() => {
      expect(screen.getByRole("status").textContent).toContain("this device only");
    });
    expect(holders).not.toHaveBeenCalled();
  });

  it("closes with Escape", async () => {
    await connectedMock();
    const onClose = vi.fn();
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={onClose} />);
    fireEvent.keyDown(screen.getByRole("searchbox"), { key: "Escape" });
    expect(onClose).toHaveBeenCalled();
  });
});
