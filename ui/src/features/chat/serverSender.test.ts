import { beforeAll, describe, expect, it } from "vitest";
import { applyLanguage } from "../../i18n";
import { isFromServer, senderLabel } from "./serverSender";

const SERVER = { senderName: "", senderCertHash: null, senderSession: null, own: false };

beforeAll(async () => {
  await applyLanguage("en");
});

describe("server messages (spec 24 FR-24.23)", () => {
  it("are messages without name, certificate and session", () => {
    expect(isFromServer(SERVER)).toBe(true);
    expect(isFromServer({ ...SERVER, own: true })).toBe(false);
    expect(isFromServer({ ...SERVER, senderSession: 4 })).toBe(false);
    expect(isFromServer({ ...SERVER, senderCertHash: "aa" })).toBe(false);
    expect(isFromServer({ ...SERVER, senderName: "Guest" })).toBe(false);
  });

  it("are shown as from Server; people keep their name", () => {
    expect(senderLabel(SERVER)).toBe("Server");
    expect(senderLabel({ ...SERVER, senderName: "Maya", senderCertHash: "aa" })).toBe("Maya");
  });
});
