import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Conversation } from "../../../api";
import { connectedMock, resetAll } from "../../channels/testUtils";
import { revealMessage } from "../reveal";
import { SearchPanel } from "./SearchPanel";

vi.mock("../reveal", () => ({ revealMessage: vi.fn() }));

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

  it("says so when nothing was found and when the query has too many words", async () => {
    await connectedMock();
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={() => {}} />);
    type("pizza");
    expect(await screen.findByText("No messages found.")).toBeTruthy();
    type("one two three four five six seven eight nine");
    expect(await screen.findByText("Use at most 8 words.")).toBeTruthy();
  });

  it("jumps to the message when a stored hit is chosen", async () => {
    const api = await connectedMock();
    api.mock.receiveMessage(LOBBY, "Pizza night on Friday", 2);
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={() => {}} />);
    type("pizza");
    fireEvent.click(await screen.findByRole("button", { name: /Pizza night on Friday/ }));
    expect(revealMessage).toHaveBeenCalledOnce();
  });

  it("moves between the hits with the arrow keys and closes with Escape on one", async () => {
    const api = await connectedMock();
    api.mock.receiveMessage(LOBBY, "Pizza night", 2);
    api.mock.receiveMessage(LOBBY, "Pizza recipe", 2);
    const onClose = vi.fn();
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={onClose} />);
    type("pizza");
    const hits = await screen.findAllByRole("button", { name: /Pizza/ });
    expect(hits).toHaveLength(2);
    (hits[0] as HTMLElement).focus();
    fireEvent.keyDown(hits[0] as HTMLElement, { key: "ArrowDown" });
    expect(hits[1]).toHaveFocus();
    fireEvent.keyDown(hits[1] as HTMLElement, { key: "ArrowDown" });
    expect(hits[1]).toHaveFocus();
    fireEvent.keyDown(hits[1] as HTMLElement, { key: "ArrowUp" });
    expect(hits[0]).toHaveFocus();
    fireEvent.keyDown(hits[0] as HTMLElement, { key: "Escape" });
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("asks the history bot when Enter is pressed, and Escape leaves the context view first", async () => {
    const api = await connectedMock();
    api.mock.offerSearchBot(1, "Mumbot", [
      { senderName: "Ann", body: "old pizza recipe", sentAt: "2026-11-10T10:00:00Z" },
    ]);
    const onClose = vi.fn();
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={onClose} />);
    type("pizza");
    await screen.findByRole("button", { name: "Also search Mumbot's history" });
    fireEvent.keyDown(screen.getByRole("searchbox"), { key: "Enter" });
    expect(await screen.findByText(/Searching Mumbot's history/)).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: /old pizza recipe/ }));
    await screen.findByRole("list", { name: "Messages around the result" });
    fireEvent.keyDown(screen.getByRole("searchbox"), { key: "Escape" });
    expect(screen.getByRole("button", { name: /old pizza recipe/ })).toBeTruthy();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("offers to try again when the history bot does not answer", async () => {
    const api = await connectedMock();
    api.mock.offerSearchBot(1, "Mumbot", [], { silent: true, delayMs: 0 });
    const remote = vi.spyOn(api, "historySearchRemote");
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={() => {}} />);
    type("pizza");
    fireEvent.click(await screen.findByRole("button", { name: "Also search Mumbot's history" }));
    expect(await screen.findByText("Mumbot did not answer.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => {
      expect(remote).toHaveBeenCalledTimes(2);
    });
  });

  it("reports a bot whose search fails outright as not answering", async () => {
    const api = await connectedMock();
    api.mock.offerSearchBot(1, "Mumbot", []);
    vi.spyOn(api, "historySearchRemote").mockRejectedValue(new Error("link down"));
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={() => {}} />);
    type("pizza");
    fireEvent.click(await screen.findByRole("button", { name: "Also search Mumbot's history" }));
    expect(await screen.findByText("Mumbot did not answer.")).toBeTruthy();
  });

  it("says the bot did not answer when the context of a hit cannot be loaded", async () => {
    const api = await connectedMock();
    api.mock.offerSearchBot(1, "Mumbot", [
      { senderName: "Ann", body: "old pizza recipe", sentAt: "2026-11-10T10:00:00Z" },
    ]);
    vi.spyOn(api, "historySearchContext").mockRejectedValue(new Error("gone"));
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(<SearchPanel serverId={1} conversation={LOBBY} onClose={() => {}} />);
    type("pizza");
    fireEvent.click(await screen.findByRole("button", { name: "Also search Mumbot's history" }));
    fireEvent.click(await screen.findByRole("button", { name: /old pizza recipe/ }));
    expect(await screen.findByText("Mumbot did not answer.")).toBeTruthy();
  });
});
