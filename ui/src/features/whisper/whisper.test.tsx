import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { MockApi, WhisperTarget } from "../../api";
import { getServerState } from "../channels/serverStore";
import { connectedMock, resetAll } from "../channels/testUtils";
import { WhisperBadge } from "./WhisperBadge";
import { WhisperBanner } from "./WhisperBanner";
import { WhisperButton } from "./WhisperPanel";
import { WhisperTargetsGroup } from "./WhisperTargetsGroup";
import {
  createWhisperTarget,
  resetWhisperStore,
  saveWhisperTargets,
  startWhisper,
} from "./whisperStore";

let api: MockApi;

const raid: WhisperTarget = {
  id: "raid",
  name: "Raid Night + sub-channels",
  receivers: { kind: "channel", path: ["Raid"], children: true, links: false, group: null },
  hotkey: "F9",
};
const anna: WhisperTarget = {
  id: "anna",
  name: "Anna",
  receivers: { kind: "people", names: ["Anna"] },
  hotkey: null,
};

beforeEach(async () => {
  resetWhisperStore();
  api = await connectedMock({ bindStore: true });
});

afterEach(() => {
  resetWhisperStore();
  resetAll();
});

/** The mock's server 1 carries voice, as after joining a channel there. */
function voiceOn(serverId: number | null = 1) {
  act(() => {
    api.mock.emit("voiceServerChanged", { serverId });
  });
}

describe("incoming whisper marks (issue #67)", () => {
  it("marks a person who whispers or shouts to the user, until they stop", () => {
    render(<WhisperBadge session={7} self={false} />);
    voiceOn();
    act(() => {
      api.mock.emit("incomingWhisperChanged", { serverId: 1, session: 7, kind: "whisper" });
    });
    const badge = screen.getByRole("img", { name: "Whispers to you" });
    expect(badge).toHaveTextContent("whispers");
    act(() => {
      api.mock.emit("incomingWhisperChanged", { serverId: 1, session: 7, kind: "shout" });
    });
    expect(screen.getByRole("img", { name: "Shouts to your channel" })).toHaveTextContent("shouts");
    act(() => {
      api.mock.emit("incomingWhisperChanged", { serverId: 1, session: 7, kind: null });
    });
    expect(screen.queryByRole("img")).toBeNull();
  });

  it("ignores marks of other servers and drops them when the voice server changes", () => {
    render(<WhisperBadge session={7} self={false} />);
    voiceOn();
    act(() => {
      api.mock.emit("incomingWhisperChanged", { serverId: 2, session: 7, kind: "whisper" });
    });
    expect(screen.queryByRole("img")).toBeNull();
    act(() => {
      api.mock.emit("incomingWhisperChanged", { serverId: 1, session: 7, kind: "whisper" });
    });
    expect(screen.getByRole("img")).toBeInTheDocument();
    act(() => {
      api.mock.emit("userRemoved", {
        serverId: 1,
        session: 7,
        actor: null,
        reason: null,
        ban: false,
      });
    });
    expect(screen.queryByRole("img")).toBeNull();
  });
});

describe("own whisper (issue #67)", () => {
  it("shows the banner, the panel chip and the own badge, and stops from the banner", async () => {
    await saveWhisperTargets([raid, anna]);
    render(
      <>
        <WhisperBanner />
        <WhisperButton className="chip" iconClassName="chip--icon" />
        <WhisperBadge session={1} self />
      </>,
    );
    await act(async () => {
      await startWhisper("raid");
    });
    expect(screen.getByText("Shouting to Raid Night + sub-channels")).toBeInTheDocument();
    const chip = screen.getByRole("button", {
      name: "Shouting to Raid Night + sub-channels · Stop",
    });
    expect(chip).toHaveTextContent("shouting");
    expect(chip).not.toHaveClass("chip--icon");
    expect(screen.getByRole("img", { name: "You are shouting" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    await waitFor(() => {
      expect(screen.queryByText(/Shouting to/)).toBeNull();
    });
    expect(screen.queryByRole("img")).toBeNull();
    expect(screen.getByRole("button", { name: "Whisper or shout" })).toHaveClass("chip--icon");
  });

  it("names the release key only for a whisper held by its key", async () => {
    await saveWhisperTargets([raid]);
    render(<WhisperBanner />);
    voiceOn();
    act(() => {
      api.mock.emit("whisperStateChanged", {
        state: { state: "active", targetId: "raid", held: true },
      });
    });
    const banner = screen.getByRole("status");
    expect(within(banner).getByText("F9").tagName).toBe("KBD");
    act(() => {
      api.mock.emit("whisperStateChanged", {
        state: { state: "active", targetId: "raid", held: false },
      });
    });
    expect(within(screen.getByRole("status")).queryByText("F9")).toBeNull();
    expect(screen.getByRole("status")).toHaveTextContent(/Stop to talk to .+ again/);
  });

  it("explains a refused whisper", async () => {
    await saveWhisperTargets([raid]);
    render(<WhisperBanner />);
    act(() => {
      api.mock.emit("whisperStateChanged", {
        state: { state: "denied", targetId: "raid", reason: "noPermission", channel: "Raid" },
      });
    });
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("Could not whisper to Raid Night + sub-channels");
    expect(alert).toHaveTextContent("The server does not allow you to whisper to Raid.");
    fireEvent.click(within(alert).getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("starts a target from the user panel menu", async () => {
    await saveWhisperTargets([raid, anna]);
    render(<WhisperButton className="chip" iconClassName="chip--icon" />);
    fireEvent.click(screen.getByRole("button", { name: "Whisper or shout" }));
    const menu = screen.getByRole("menu", { name: "Whisper and shout targets" });
    fireEvent.click(within(menu).getByRole("menuitem", { name: /^Anna/ }));
    const stop = await screen.findByRole("button", { name: "Whispering to Anna · Stop" });
    expect(stop).toHaveTextContent("whispering");
    fireEvent.click(stop);
    expect(await screen.findByRole("button", { name: "Whisper or shout" })).toBeInTheDocument();
  });
});

describe("whisper targets in Settings (issue #67)", () => {
  it("creates a target from a person menu draft and saves it", async () => {
    render(<WhisperTargetsGroup />);
    act(() => {
      createWhisperTarget({ name: "Anna", receivers: { kind: "people", names: ["Anna"] } });
    });
    const name = await screen.findByPlaceholderText("Name");
    expect(name).toHaveValue("Anna");
    expect(screen.getByRole("radio", { name: "People" })).toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Saved.")).toBeInTheDocument();
    const saved = await api.whisperSetup();
    expect(saved.targets).toEqual([
      expect.objectContaining({ name: "Anna", receivers: { kind: "people", names: ["Anna"] } }),
    ]);
    expect(screen.getByRole("button", { name: /Anna.*1 person · whisper.*Not set/ })).toBeVisible();
  });

  it("offers no bot without voice as a receiver (issue #458)", async () => {
    const anna = getServerState().users.get(2);
    if (!anna) throw new Error("Anna is missing");
    act(() => {
      api.mock.upsertUser({
        ...anna,
        session: 20,
        name: "Relay",
        bot: { voice: false, modules: ["peer"] },
      });
      api.mock.upsertUser({
        ...anna,
        session: 21,
        name: "DJ Byte",
        bot: { voice: true, modules: ["music"] },
      });
    });
    render(<WhisperTargetsGroup />);
    act(() => {
      createWhisperTarget({ name: "Anna", receivers: { kind: "people", names: ["Anna"] } });
    });
    expect(await screen.findByRole("checkbox", { name: "DJ Byte" })).toBeInTheDocument();
    expect(screen.queryByRole("checkbox", { name: "Relay" })).not.toBeInTheDocument();
  });

  it("captures a hold-to-talk key and refuses one already in use", async () => {
    await saveWhisperTargets([raid, anna]);
    render(<WhisperTargetsGroup />);
    fireEvent.click(await screen.findByRole("button", { name: /^Anna/ }));
    const set = screen.getByRole("button", { name: "Set key" });
    fireEvent.click(set);
    fireEvent.keyDown(set, { key: "F9", code: "F9" });
    expect(await screen.findByText(/already push-to-talk/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Set key" }));
    fireEvent.keyDown(screen.getByRole("button", { name: "Press a key…" }), {
      key: "F10",
      code: "F10",
    });
    expect(await screen.findByRole("button", { name: "Change" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Saved.");
    const saved = await api.whisperSetup();
    expect(saved.targets.find((target) => target.id === "anna")?.hotkey).toBe("F10");
  });

  it("explains why keys are unavailable instead of offering capture", async () => {
    api.mock.setWhisperKeysUnavailable(true);
    await saveWhisperTargets([raid]);
    render(<WhisperTargetsGroup />);
    expect(await screen.findByText(/not available in this Wayland session/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Change" })).toBeNull();
  });

  it("asks for a name and for receivers before saving a new target", async () => {
    render(<WhisperTargetsGroup />);
    fireEvent.click(await screen.findByRole("button", { name: "+ New target" }));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(screen.getByText("Give the target a name.")).toBeInTheDocument();
    fireEvent.change(screen.getByPlaceholderText("Name"), { target: { value: "Friends" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(screen.getByText("Pick at least one person or a channel.")).toBeInTheDocument();
    expect((await api.whisperSetup()).targets).toEqual([]);
  });

  it("edits a channel target and saves the changed options", async () => {
    await saveWhisperTargets([raid]);
    render(<WhisperTargetsGroup />);
    const children = await screen.findByRole("checkbox", { name: "Include sub-channels" });
    expect(children).toBeChecked();
    fireEvent.click(children);
    fireEvent.click(screen.getByRole("checkbox", { name: "Include linked channels" }));
    fireEvent.change(screen.getByLabelText(/Only members of a group/), {
      target: { value: "officers" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Saved.");
    const saved = (await api.whisperSetup()).targets[0];
    expect(saved?.receivers).toEqual({
      kind: "channel",
      path: ["Raid"],
      children: false,
      links: true,
      group: "officers",
    });
  });

  it("switches a target from people to a channel and back", async () => {
    await saveWhisperTargets([anna]);
    render(<WhisperTargetsGroup />);
    fireEvent.click(await screen.findByRole("radio", { name: /^Channel/ }));
    expect(screen.getByRole("radio", { name: /^Channel/ })).toBeChecked();
    expect(screen.getByRole("combobox")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("radio", { name: "People" }));
    expect(screen.getByRole("radio", { name: "People" })).toBeChecked();
    expect(screen.queryByRole("combobox")).toBeNull();
  });

  it("deletes a saved target and drops an unsaved one without saving", async () => {
    await saveWhisperTargets([raid, anna]);
    render(<WhisperTargetsGroup />);
    fireEvent.click(await screen.findByRole("button", { name: /^Anna/ }));
    fireEvent.click(screen.getByRole("button", { name: "Delete target" }));
    await waitFor(async () => {
      expect((await api.whisperSetup()).targets.map((target) => target.id)).toEqual(["raid"]);
    });
    fireEvent.click(screen.getByRole("button", { name: "+ New target" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete target" }));
    expect((await api.whisperSetup()).targets).toHaveLength(1);
  });

  it("cancels a key capture with Escape and removes a set key", async () => {
    await saveWhisperTargets([raid]);
    render(<WhisperTargetsGroup />);
    const change = await screen.findByRole("button", { name: "Change" });
    fireEvent.click(change);
    fireEvent.keyDown(screen.getByRole("button", { name: "Press a key…" }), { key: "Escape" });
    expect(screen.getByRole("button", { name: "Change" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Remove key" }));
    expect(screen.getByRole("button", { name: "Set key" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Saved.");
    expect((await api.whisperSetup()).targets[0]?.hotkey).toBeNull();
  });
});
