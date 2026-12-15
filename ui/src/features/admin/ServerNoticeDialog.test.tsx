import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MockApi } from "../../api";
import { getServerState } from "../channels/serverStore";
import { connectedMock, resetAll, stubDialog } from "../channels/testUtils";
import { ServerNoticeDialog } from "./ServerNoticeDialog";

let api: MockApi;
const LIMITS = { text: 5000, image: 131072 };

beforeEach(async () => {
  api = await connectedMock({ bindStore: true });
  stubDialog();
});

afterEach(() => {
  vi.restoreAllMocks();
  resetAll();
});

function open(initialHtml = "<p>Welcome</p>") {
  const onClose = vi.fn();
  render(
    <ServerNoticeDialog serverId={1} initialHtml={initialHtml} limits={LIMITS} onClose={onClose} />,
  );
  const dialog = screen.getByRole("dialog", { name: "Edit server notice" });
  const field = within(dialog).getByRole("textbox", { name: "Server notice" });
  const save = within(dialog).getByRole("button", { name: "Save changes" });
  return { dialog, field, save, onClose };
}

function type(field: HTMLElement, html: string): void {
  act(() => {
    field.innerHTML = html;
    fireEvent.input(field);
  });
}

function grantRootWrite(): void {
  const root = getServerState().channels.get(0);
  if (!root) throw new Error("seed channel missing");
  act(() => {
    api.mock.updateChannel(0, { ...root, permissions: { ...root.permissions, write: true } });
  });
}

describe("the server notice dialog", () => {
  it("keeps Save off until the notice changes, then shows the unsaved hint", () => {
    const { dialog, field, save } = open();
    expect(save).toBeDisabled();
    type(field, "<p>Welcome back</p>");
    expect(save).toBeEnabled();
    expect(dialog).toHaveTextContent("Unsaved changes");
  });

  it("sends only the description to the Root channel and closes", async () => {
    grantRootWrite();
    const edit = vi.spyOn(api, "channelEdit");
    const { field, save, onClose } = open();
    type(field, "<p>New notice</p>");
    fireEvent.click(save);
    await waitFor(() => {
      expect(onClose).toHaveBeenCalled();
    });
    const change = edit.mock.calls[0]?.[2];
    expect(edit.mock.calls[0]?.[1]).toBe(0);
    expect(change?.name).toBeNull();
    expect(change?.parentId).toBeNull();
    expect(change?.description).toContain("New notice");
  });

  it("shows the server's refusal and stays open", async () => {
    const { dialog, field, save, onClose } = open();
    type(field, "<p>No rights</p>");
    fireEvent.click(save);
    expect(await within(dialog).findByRole("alert")).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
    expect(save).toBeEnabled();
  });

  it("reports a failed send in plain words", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "channelEdit").mockRejectedValueOnce(new Error("boom"));
    const { dialog, field, save, onClose } = open();
    type(field, "<p>Changed</p>");
    fireEvent.click(save);
    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      "The change could not be sent",
    );
    expect(onClose).not.toHaveBeenCalled();
  });

  it("closes on Cancel without sending anything", () => {
    const edit = vi.spyOn(api, "channelEdit");
    const { dialog, onClose } = open();
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(onClose).toHaveBeenCalled();
    expect(edit).not.toHaveBeenCalled();
  });
});
