import { describe, expect, it } from "vitest";
import type { ChatMessage } from "../../api";
import { OUTGOING_PREFIX } from "./chatStore";
import { EDIT_LIMIT_MS, lastEditable, ownActionsOf } from "./ownActions";

const NOW = Date.parse("2026-06-15T12:00:00Z");
const CONTEXT = { selfSession: 7, allowHtml: true, now: NOW };
const IMG = '<img src="data:image/png;base64,iVBORw0KGgo=">';

function message(id: string, patch: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id,
    conversation: { kind: "channel", channelId: 1 },
    senderName: "Alex",
    senderCertHash: "aa",
    senderSession: 7,
    own: true,
    sentAt: new Date(NOW - 60_000).toISOString(),
    body: "hello",
    dismissedPreviews: [],
    syncedFrom: null,
    passedOn: false,
    editedAt: null,
    deletedAt: null,
    quoteKeys: [],
    pending: null,
    reported: null,
    reactions: [],
    file: null,
    ...patch,
  };
}

describe("own message actions", () => {
  it("offers Edit and Delete on an own sent message only", () => {
    expect(ownActionsOf(message("1"), CONTEXT)).toEqual({ edit: "editable", remove: true });
    expect(ownActionsOf(message("2", { own: false }), CONTEXT)).toEqual({
      edit: null,
      remove: false,
    });
  });

  it("offers nothing on a deleted message or one that was not sent yet", () => {
    const deleted = message("1", { deletedAt: new Date(NOW).toISOString(), body: "" });
    expect(ownActionsOf(deleted, CONTEXT)).toEqual({ edit: null, remove: false });
    expect(ownActionsOf(message(`${OUTGOING_PREFIX}1`), CONTEXT)).toEqual({
      edit: null,
      remove: false,
    });
  });

  it("lets a guest change only messages of the current session (FR-21.22)", () => {
    const guest = { senderCertHash: null };
    expect(ownActionsOf(message("1", guest), CONTEXT).remove).toBe(true);
    expect(ownActionsOf(message("1", { ...guest, senderSession: 3 }), CONTEXT).remove).toBe(false);
    expect(ownActionsOf(message("1", { ...guest, senderSession: null }), CONTEXT).remove).toBe(
      false,
    );
    expect(
      ownActionsOf(message("1", { ...guest, senderSession: null }), {
        ...CONTEXT,
        selfSession: null,
      }).remove,
    ).toBe(false);
  });

  it("stops offering Edit after 24 hours but keeps Delete (FR-21.3)", () => {
    const at = (age: number) => message("1", { sentAt: new Date(NOW - age).toISOString() });
    expect(ownActionsOf(at(EDIT_LIMIT_MS - 1000), CONTEXT).edit).toBe("editable");
    expect(ownActionsOf(at(EDIT_LIMIT_MS), CONTEXT)).toEqual({ edit: null, remove: true });
  });

  it("has no Edit on a picture and a disabled one on what the field cannot express", () => {
    expect(ownActionsOf(message("1", { body: IMG }), CONTEXT)).toEqual({
      edit: null,
      remove: true,
    });
    expect(ownActionsOf(message("1", { body: "<u>x</u>" }), CONTEXT)).toEqual({
      edit: "unsupported",
      remove: true,
    });
  });

  it("finds the newest editable message for the Up arrow, skipping the others (AC-21.8)", () => {
    const old = message("1");
    const messages = [
      old,
      message("2", { body: "newest editable" }),
      message("3", { body: IMG }),
      message("4", { sentAt: new Date(NOW - EDIT_LIMIT_MS - 1).toISOString() }),
      message("5", { own: false }),
    ];
    expect(lastEditable(messages, CONTEXT)?.id).toBe("2");
    expect(lastEditable([messages[4] as ChatMessage], CONTEXT)).toBeNull();
  });
});
