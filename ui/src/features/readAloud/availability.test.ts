import { describe, expect, it } from "vitest";
import { blocksSwitch, unavailableKey } from "./availability";

describe("unavailableKey", () => {
  it("has no reason while read aloud works or was not checked yet", () => {
    expect(unavailableKey("available", "Linux")).toBeNull();
    expect(unavailableKey("unknown", undefined)).toBeNull();
  });

  it("names a speech service that stopped answering on every system", () => {
    expect(unavailableKey("notResponding", "Windows 11")).toBe(
      "readAloud.unavailable.notResponding",
    );
  });

  it("explains a missing voice in the words of the system", () => {
    expect(unavailableKey("noVoice", "Windows 11")).toBe("readAloud.unavailable.windowsNoVoice");
    expect(unavailableKey("notInstalled", "macOS 14")).toBe("readAloud.unavailable.macNoVoice");
    expect(unavailableKey("noVoice", "Mac OS X")).toBe("readAloud.unavailable.macNoVoice");
  });

  it("tells Linux users apart between a missing service and a missing voice", () => {
    expect(unavailableKey("notInstalled", "Arch Linux")).toBe(
      "readAloud.unavailable.dispatcherMissing",
    );
    expect(unavailableKey("noVoice", undefined)).toBe("readAloud.unavailable.dispatcherNoVoice");
  });
});

describe("blocksSwitch", () => {
  it("blocks the switch only without service or voice", () => {
    expect(blocksSwitch("notInstalled")).toBe(true);
    expect(blocksSwitch("noVoice")).toBe(true);
    expect(blocksSwitch("notResponding")).toBe(false);
    expect(blocksSwitch("available")).toBe(false);
  });
});
