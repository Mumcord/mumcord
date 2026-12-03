import type { TFunction } from "i18next";
import { describe, expect, it } from "vitest";
import phrases from "../../locales/en/speech.json";
import { spokenLine, spokenName, type SpokenMessage, type SpokenOptions } from "./spokenLine";

const t = ((key: keyof typeof phrases, values: Record<string, string> = {}) =>
  phrases[key].replace(
    /\{\{(\w+)\}\}/g,
    (_, name: string) => values[name] ?? "",
  )) as never as TFunction<"speech">;

const defaults: SpokenOptions = { senderName: true, shortenLong: true };

function say(body: string, extra: Partial<SpokenMessage> = {}, options = defaults): string {
  return spokenLine(
    { body, senderName: "Alex", private: false, file: false, ...extra },
    options,
    t,
  );
}

describe("spokenLine", () => {
  it("reads the sender's name first, or only the text", () => {
    expect(say("see you in five")).toBe("Alex: see you in five");
    expect(say("see you in five", {}, { ...defaults, senderName: false })).toBe("see you in five");
    expect(say("see you in five", { private: true })).toBe("Alex, private: see you in five");
  });

  it("reads plain words only: no markup, no script or style content", () => {
    expect(
      say(
        "<b>bold</b> <ul><li>one</li><li>two</li></ul><script>alert(1)</script><style>p{}</style>",
      ),
    ).toBe("Alex: bold one two");
  });

  it("never turns on speech markup", () => {
    const line = say('<prosody rate="x-slow">slow</prosody> &lt;break time="10s"/&gt;');
    expect(line).toBe('Alex: slow <break time="10s"/>');
  });

  it("replaces every address with one word 'link'", () => {
    const line = say("look at https://example.org/a/very/long/path?x=1 now");
    expect(line).toBe("Alex: look at link now");
    expect(say("a https://a.example https://b.example, www.c.example b")).toBe("Alex: a link b");
    expect(say('see <a href="https://example.org">the docs</a>')).toBe("Alex: see link");
  });

  it("says who sent an image or a file", () => {
    expect(say('<img src="data:image/png;base64,AAAA">')).toBe("Alex sent an image.");
    expect(say("", { file: true })).toBe("Alex sent a file.");
    expect(say('look <img src="data:image/png;base64,AAAA">')).toBe("Alex: look image");
  });

  it("cuts long text at a word boundary and says 'and more'", () => {
    const long = "word ".repeat(400);
    const short = say(long, {}, { ...defaults, senderName: false });
    expect(short.endsWith(" … and more.")).toBe(true);
    expect(short.replace(" … and more.", "").length).toBeLessThanOrEqual(300);
    expect(short.replace(" … and more.", "").endsWith("word")).toBe(true);
    const off = say(long, {}, { senderName: false, shortenLong: false });
    expect(off.replace(" … and more.", "").length).toBeLessThanOrEqual(1_000);
    expect(off.length).toBeGreaterThan(900);
  });

  it("shortens runs of one character and of emoji", () => {
    expect(say("heeeeeeey!!!!!!!!")).toBe("Alex: heeey!!!");
    expect(say("😀😁😂🤣😃😄😅😆")).toBe("Alex: 😀😁😂");
    expect(say("👍 👍 👍 👍 👍 ok")).toBe("Alex: 👍 👍 👍 ok");
  });

  it("removes control characters and direction marks", () => {
    expect(say("a\u202Eb\u200Fc")).toBe("Alex: a b c");
    expect(say("\u200B")).toBe("");
  });

  it("reads a mention as the name, without the sign", () => {
    expect(say("@You I'll set up the server")).toBe("Alex: You I'll set up the server");
  });

  it("limits names to 32 plain characters", () => {
    const name = `${"N".repeat(60)}\u0007`;
    expect(spokenName(name)).toBe("N".repeat(32));
    expect(say("hi", { senderName: name })).toBe(`${"N".repeat(32)}: hi`);
  });
});
