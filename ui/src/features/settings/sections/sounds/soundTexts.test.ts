import { beforeAll, describe, expect, it } from "vitest";
import type { PackInfo, PackProblem } from "../../../../api";
import { applyLanguage, i18n } from "../../../../i18n";
import {
  customProblemText,
  fileSize,
  packMeta,
  packProblemText,
  rejectedBadge,
  soundLabel,
} from "./soundTexts";
import { eventOfSound } from "./soundSources";

const t = i18n.getFixedT("en", "settings");

beforeAll(async () => {
  await applyLanguage("en");
});

describe("sound pack texts", () => {
  it("say every reason a pack is refused in plain words", () => {
    const problems: [PackProblem, string][] = [
      [{ kind: "notZip" }, "The file is not a zip file, or it is damaged."],
      [{ kind: "tooLarge" }, "The file is larger than 40 MB."],
      [{ kind: "tooManyEntries" }, "The pack has more than 100 files."],
      [
        { kind: "badEntry", file: "sub/a.ogg" },
        "“sub/a.ogg”: folders, links and encrypted files are not allowed in a pack.",
      ],
      [{ kind: "manifestMissing" }, "The pack description (manifest.json) is missing."],
      [{ kind: "manifestInvalid" }, "The pack description (manifest.json) can't be read."],
      [{ kind: "manifestField", field: "author" }, "The pack description has no valid author."],
      [{ kind: "newerFormat", format: 2 }, "The pack is made for a newer Mumcord."],
      [{ kind: "unsupported", file: "a.aiff" }, "“a.aiff”: this audio format isn't supported."],
      [{ kind: "unreadable", file: "b.ogg" }, "“b.ogg”: this sound file can't be read."],
      [
        { kind: "duplicate", sound: "user_left" },
        "Two files are for the same sound: Someone leaves your channel.",
      ],
      [{ kind: "noSounds" }, "No usable sound is left in the pack."],
    ];
    for (const [problem, text] of problems) expect(packProblemText(problem, t)).toBe(text);
  });

  it("badge left-out sounds and explain unusable own files", () => {
    expect(rejectedBadge({ kind: "tooLong", ms: 5200 }, t)).toBe("Too long: 5.2 s");
    expect(rejectedBadge({ kind: "tooLarge", bytes: 2_000_000 }, t)).toBe("Too large");
    expect(rejectedBadge({ kind: "unsupported" }, t)).toBe("Unsupported type");
    expect(rejectedBadge({ kind: "unreadable" }, t)).toBe("Can't be read");
    expect(customProblemText({ kind: "tooLarge", bytes: 1_400_000 }, t)).toBe(
      "This file is 1.4 MB. Sound files can be at most 1 MB. Make it smaller and choose it again.",
    );
    expect(customProblemText({ kind: "unsupported" }, t)).toMatch(/^Mumcord can't play/);
    expect(customProblemText({ kind: "unreadable" }, t)).toMatch(/^This file can't be read/);
  });

  it("names sounds, sizes and other built-in packs", () => {
    expect(soundLabel("undeafen", t)).toBe("You undeafen yourself");
    expect(soundLabel("banned", t)).toBe("You are banned from a server");
    expect(soundLabel("party_horn", t)).toBe("party_horn");
    expect(eventOfSound("server_left")).toBe("serverPresence");
    expect(eventOfSound("party_horn")).toBeNull();
    expect(fileSize(300, t)).toBe("1 KB");
    const other: PackInfo = {
      id: "future",
      manifest: { format: 1, name: "Future", author: "M", version: "1", description: null },
      builtIn: true,
      sounds: [],
      bytes: 1,
    };
    expect(packMeta(other, t)).toBe("Built in");
  });
});
