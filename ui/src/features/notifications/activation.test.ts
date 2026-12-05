import { describe, expect, it } from "vitest";
import type { ChannelInfo, NotificationActivated } from "../../api";
import type { ServerState } from "../channels";
import { activationTarget } from "./activation";

function state(serverId: number | null, channelIds: number[]): ServerState {
  return {
    serverId,
    channels: new Map(channelIds.map((id) => [id, { id } as unknown as ChannelInfo])),
  } as unknown as ServerState;
}

const RAID_MESSAGE: NotificationActivated = {
  serverId: 1,
  conversation: { kind: "channel", channelId: 2 },
  messageId: "m-42",
};

describe("activationTarget (issue #1006)", () => {
  it("opens the channel at the announced message", () => {
    expect(activationTarget(state(1, [1, 2]), RAID_MESSAGE)).toEqual({
      kind: "open",
      serverId: 1,
      conversation: { kind: "channel", channelId: 2 },
      messageId: "m-42",
    });
  });

  it("opens the private chat with that person at the message, even after they left", () => {
    const pm: NotificationActivated = {
      serverId: 1,
      conversation: { kind: "private", certHash: "abc" },
      messageId: "p-1",
    };
    expect(activationTarget(state(1, [1]), pm)).toEqual({ kind: "open", ...pm });
  });

  it("only shows the window when the channel is gone", () => {
    expect(activationTarget(state(1, [1]), RAID_MESSAGE)).toEqual({ kind: "window" });
  });

  it("only shows the window when the server is no longer connected", () => {
    expect(activationTarget(state(null, []), RAID_MESSAGE)).toEqual({ kind: "window" });
  });
});
