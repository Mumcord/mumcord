import { beforeAll, describe, expect, it } from "vitest";
import { applyLanguage, i18n } from "../../../i18n";
import { failReasonText, filesUnavailableText } from "./fileTexts";

let t: ReturnType<typeof i18n.getFixedT<"en", "files">>;
let tP2p: ReturnType<typeof i18n.getFixedT<"en", "p2p">>;

beforeAll(async () => {
  await applyLanguage("en");
  t = i18n.getFixedT("en", "files");
  tP2p = i18n.getFixedT("en", "p2p");
});

describe("filesUnavailableText", () => {
  it("explains each reason file sharing is unavailable", () => {
    expect(filesUnavailableText(tP2p, { kind: "noRelay" })).toBe(
      "This server has no relay, so file sharing isn't available.",
    );
    expect(filesUnavailableText(tP2p, { kind: "relayNoFiles" })).toBe(
      "This server's relay doesn't allow file sharing.",
    );
    expect(filesUnavailableText(tP2p, { kind: "noCertificate" })).toBe(
      "File sharing needs a client certificate.",
    );
  });

  it("names the peer-to-peer setting that needs the relay", () => {
    expect(filesUnavailableText(tP2p, { kind: "p2pMode", mode: "off" })).toContain("Off");
    expect(filesUnavailableText(tP2p, { kind: "p2pMode", mode: "directOnly" })).toContain(
      "Direct only",
    );
  });
});

describe("failReasonText", () => {
  const text = (reason: Parameters<typeof failReasonText>[2]) =>
    failReasonText(t, tP2p, reason, "Anna");

  it("names the sender where they matter", () => {
    expect(text({ kind: "noAnswer" })).toBe("Anna did not answer");
    expect(text({ kind: "busy" })).toBe("Anna is busy, try again later");
  });

  it("explains connection problems with the relay's reason when there is one", () => {
    expect(text({ kind: "connect", reason: null })).toBe("Couldn't connect through the relay");
    expect(text({ kind: "connect", reason: { kind: "unreachable" } })).toBe(
      "Couldn't connect through the relay: The relay could not be reached over UDP or TCP 443.",
    );
    expect(text({ kind: "stalled" })).toBe("The transfer stalled");
    expect(text({ kind: "connectionLost" })).toBe("The connection was lost");
  });

  it("names the folder that is full and passes other errors on as they are", () => {
    expect(text({ kind: "noSpace", folder: "/home/x/Downloads" })).toBe(
      "Not enough disk space in /home/x/Downloads",
    );
    expect(text({ kind: "io", message: "permission denied" })).toBe("permission denied");
  });
});
