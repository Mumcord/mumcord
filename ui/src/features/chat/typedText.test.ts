import { describe, expect, it } from "vitest";
import type { ChatMessage } from "../../api";
import { markdownToHtml } from "./markdown";
import { quoteHtml } from "./reply";
import { editedBody, editSource, htmlToTyped, typedToHtml } from "./typedText";

const IMG = '<img src="data:image/png;base64,iVBORw0KGgo=">';
const FULL = `<img src="data:image/png;base64,iVBORw0KGgo=" data-mumcord-full="${"a".repeat(64)}:1200">`;

function message(body: string, file: ChatMessage["file"] = null): ChatMessage {
  return {
    id: "m1",
    conversation: { kind: "channel", channelId: 1 },
    senderName: "Alex",
    senderCertHash: "aa",
    senderSession: 1,
    own: true,
    body,
    sentAt: new Date().toISOString(),
    syncedFrom: null,
    passedOn: false,
    dismissedPreviews: [],
    file,
    editedAt: null,
    deletedAt: null,
    quoteKeys: [],
    pending: null,
    reported: null,
    reactions: [],
  };
}

/** What the engine stores for typed text: the sent HTML, cleaned once more with its own `rel`. */
function stored(typed: string): string {
  return markdownToHtml(typed).replaceAll(
    'rel="noopener noreferrer"',
    'rel="noopener noreferrer nofollow"',
  );
}

describe("typed text round trip", () => {
  it.each([
    "Evening! Did anyone look into the crahs from last night yet?",
    "two\nlines",
    "first paragraph\n\nsecond paragraph",
    "**bold**, *italic*, ~~gone~~ and `code`",
    "***both***",
    "a link https://example.org/path?a=1&b=2 in text",
    "[the docs](https://example.org/docs)",
    "mail me: someone@example.org",
    "@Priya and #Lobby and an emoji 🎉",
    "quotes \"double\" and 'single' & an ampersand",
    "raw <b>html</b> is text",
    "a ``code with ` one`` tick",
    "```\nplain code\n  indented\n```",
    "```rust\nfn main() {}\n```",
    "before\n\n```js\nlet a = 1;\n```\n\nafter",
    "> quoted line\n> second line\n\nand the answer",
    "- one\n- two\n- three",
    "1. one\n2. two",
    "3. three\n4. four",
    "# Title\n\ntext",
    "above\n\n---\n\nbelow",
    "snake_case_name and 2 * 3 * 4",
    "not \\*italic\\* at all",
    "\\# not a heading",
    "1\\. not a list",
    ">_> stays text",
  ])("loads %j back into the field without loss", (typed) => {
    const html = stored(typed);
    const back = htmlToTyped(html, true);
    expect(back).not.toBeNull();
    expect(markdownToHtml(back ?? "")).toBe(markdownToHtml(typed));
  });

  it("gives back what was typed for everyday text", () => {
    for (const typed of ["hello **there**", "two\nlines", "- one\n- two", "see `x` and *y*"]) {
      expect(htmlToTyped(stored(typed), true)).toBe(typed);
    }
  });

  it("escapes characters only when they would otherwise turn into formatting", () => {
    expect(htmlToTyped("snake_case_name", true)).toBe("snake_case_name");
    expect(htmlToTyped("*stars*", true)).toBe("\\*stars\\*");
  });

  it("reads quotes and apostrophes however the stored text spells them", () => {
    // The engine stores `'` and `"` in text as they are; the field writes them as entities.
    for (const html of ['I\'ll bring the "snacks".', "I&#39;ll bring the &quot;snacks&quot;."]) {
      expect(htmlToTyped(html, true)).toBe('I\'ll bring the "snacks".');
      expect(htmlToTyped(html, false)).toBe('I\'ll bring the "snacks".');
    }
    const formatted = stored("**it's** *it's*").replaceAll("&#39;", "'");
    expect(htmlToTyped(formatted, true)).toBe("**it's** *it's*");
  });

  it.each([
    "<b>bold from another client</b>",
    '<span style="color:#ff0000">red</span>',
    "<u>underlined</u>",
    "<table><tr><td>cell</td></tr></table>",
    '<div data-mumcord-card="v=1&amp;title=Hi"><b>Hi</b><div data-mumcord-card="body">text</div></div>',
    `text ${IMG} text`,
    '<a href="https://example.org" title="tip">link</a>',
    "<ul><li>one<br>more</li></ul>",
    '<font color="#00ff00">green</font>',
  ])("refuses %j, which the field cannot express", (html) => {
    expect(htmlToTyped(html, true)).toBeNull();
  });

  it("reads text of a plain-text server as it is", () => {
    const html = typedToHtml('a *star* & <tag>\nnext "line"', false);
    expect(htmlToTyped(html, false)).toBe('a *star* & <tag>\nnext "line"');
    expect(htmlToTyped("<b>bold</b>", false)).toBeNull();
  });
});

describe("edit source", () => {
  it("loads plain text and puts the new text in its place", () => {
    const source = editSource(message(stored("the crahs")), true);
    expect(source).toMatchObject({ kind: "editable", text: "the crahs", quote: "" });
    if (source.kind !== "editable") return;
    expect(editedBody(source, typedToHtml("the crash", true))).toBe("the crash");
  });

  it("keeps the quote of a reply and loads only the typed part (FR-21.7)", () => {
    const quote = quoteHtml({ name: "Priya <3", snippet: 'Anyone "tried" it?' }, true);
    const source = editSource(message(quote + stored("**not** yet")), true);
    expect(source).toMatchObject({ kind: "editable", text: "**not** yet", quote });
    if (source.kind !== "editable") return;
    expect(editedBody(source, typedToHtml("yes", true))).toBe(`${quote}yes`);
  });

  it("keeps the quote of a reply on a plain-text server", () => {
    const quote = quoteHtml({ name: "Priya", snippet: "Anyone?" }, false);
    const source = editSource(message(`${quote}not yet`), false);
    expect(source).toMatchObject({ kind: "editable", text: "not yet", quote });
  });

  it("does not take a typed quote block for a reply quote", () => {
    const source = editSource(message(stored("> Name: said\n\nanswer")), true);
    expect(source).toMatchObject({ kind: "editable", quote: "" });
    if (source.kind !== "editable") return;
    expect(markdownToHtml(source.text)).toBe(markdownToHtml("> Name: said\n\nanswer"));
  });

  it("keeps pictures and full-size markers exactly as stored (FR-21.5)", () => {
    const after = editSource(message(`a caption<br>${FULL}${IMG}`), true);
    expect(after).toEqual({
      kind: "editable",
      text: "a caption",
      quote: "",
      before: "",
      after: `<br>${FULL}${IMG}`,
    });
    const before = editSource(message(`${IMG}<br>a caption`), true);
    expect(before).toMatchObject({ kind: "editable", text: "a caption", before: `${IMG}<br>` });
    if (before.kind !== "editable") return;
    expect(editedBody(before, "new")).toBe(`${IMG}<br>new`);
    expect(editedBody(before, "")).toBe(`${IMG}<br>`);
  });

  it("has nothing to edit in a picture or a file card", () => {
    expect(editSource(message(IMG), true)).toEqual({ kind: "attachment" });
    expect(editSource(message(`${IMG}<br>${FULL}`), true)).toEqual({ kind: "attachment" });
    const file = { shareId: "s1" } as NonNullable<ChatMessage["file"]>;
    expect(editSource(message("Alex shared notes.txt", file), true)).toEqual({
      kind: "attachment",
    });
  });

  it("marks a message card and foreign HTML as not editable (FR-21.6)", () => {
    expect(editSource(message("<u>underlined</u>"), true)).toEqual({ kind: "unsupported" });
    expect(
      editSource(
        message(
          '<div data-mumcord-card="v=1&amp;title=Hi"><b>Hi</b><div data-mumcord-card="body">text</div></div>',
        ),
        true,
      ),
    ).toEqual({ kind: "unsupported" });
    expect(editSource(message(typedToHtml('[card title="Hi"]text[/card]', true)), true)).toEqual({
      kind: "unsupported",
    });
  });
});
