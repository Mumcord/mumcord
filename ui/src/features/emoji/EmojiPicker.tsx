/**
 * The emoji picker of spec 27 (FR-27.8 … FR-27.13, mockup 1): search, category tabs, a
 * virtualized 9-column grid and a footer with the preview and the skin tones. Used by the
 * message field and by reactions ("More" and the "+" chip).
 */
import {
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
} from "react";
import { useTranslation } from "react-i18next";
import {
  CATEGORIES,
  EMOJI,
  emojiName,
  lookup,
  pictureUrl,
  searchEmoji,
  toneName,
  useEmojiNames,
  withTone,
  type CategoryId,
  type Emoji,
  type SkinTone,
} from "./data";
import { setSkinTone, usageCount, useRecentEmoji, useSkinTone } from "./usage";
import "./emoji.css";

const COLUMNS = 9;
const ROW = 36;
const HEADING = 28;
const SEARCH_LIMIT = 90;
const TONE_SWATCHES = ["✋", "✋🏻", "✋🏼", "✋🏽", "✋🏾", "✋🏿"];

type Section = { id: CategoryId | "recent" | "search"; emoji: readonly Emoji[] };
type Line =
  | { kind: "heading"; section: Section; top: number }
  | { kind: "row"; section: Section; first: number; cells: readonly Emoji[]; top: number };

export interface EmojiPickerProps {
  /** Called with the emoji (tone applied); `keepOpen` for Shift+Enter and Shift+click. */
  onPick: (emoji: string, keepOpen: boolean) => void;
  onClose: () => void;
  /** Emoji that cannot be picked here, with the reason (reaction caps, FR-27.43). */
  disabled?: (emoji: string) => string | null;
  className?: string;
}

export function EmojiImage({ emoji, label }: { emoji: string; label?: string }) {
  return (
    <img
      className="emoji"
      src={pictureUrl(emoji)}
      alt={label ?? ""}
      draggable={false}
      data-emoji={emoji}
      loading="lazy"
    />
  );
}

function layout(sections: readonly Section[]): { lines: Line[]; height: number } {
  const lines: Line[] = [];
  let top = 0;
  for (const section of sections) {
    if (section.emoji.length === 0) continue;
    lines.push({ kind: "heading", section, top });
    top += HEADING;
    for (let i = 0; i < section.emoji.length; i += COLUMNS) {
      lines.push({
        kind: "row",
        section,
        first: i,
        cells: section.emoji.slice(i, i + COLUMNS),
        top,
      });
      top += ROW;
    }
  }
  return { lines, height: top };
}

export function EmojiPicker({ onPick, onClose, disabled, className }: EmojiPickerProps) {
  const { t, i18n } = useTranslation("chat");
  const language = i18n.language;
  useEmojiNames(language);
  const tone = useSkinTone();
  const recent = useRecentEmoji();
  const [query, setQuery] = useState("");
  const [focus, setFocus] = useState(0);
  const [hover, setHover] = useState<Emoji | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const savedScroll = useRef(0);
  const scroller = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const focusGrid = useRef(true);

  const sections = useMemo<Section[]>(() => {
    if (query.trim() !== "") {
      const hits = searchEmoji(query, language, SEARCH_LIMIT, (e) => usageCount(e.seq));
      return [{ id: "search", emoji: hits.map((h) => h.emoji) }];
    }
    const recentEmoji = recent.flatMap((seq) => lookup(seq)?.emoji ?? []);
    return [
      { id: "recent", emoji: recentEmoji },
      ...CATEGORIES.map((id) => ({ id, emoji: EMOJI.filter((e) => e.category === id) })),
    ];
  }, [query, language, recent]);
  const { lines, height } = useMemo(() => layout(sections), [sections]);
  const flat = useMemo(() => sections.flatMap((s) => s.emoji), [sections]);
  const focused = flat[Math.min(focus, flat.length - 1)] ?? null;
  const preview = hover ?? focused;

  // Where each flat index sits: its line and column, for arrow keys and scrolling.
  const positions = useMemo(() => {
    const out: { line: number; column: number }[] = [];
    lines.forEach((line, index) => {
      if (line.kind === "row") line.cells.forEach((_, column) => out.push({ line: index, column }));
    });
    return out;
  }, [lines]);

  const [viewport, setViewport] = useState(288);
  const visible = lines.filter(
    (l) => l.top + ROW >= scrollTop - ROW * 2 && l.top <= scrollTop + viewport + ROW * 2,
  );
  const activeSection =
    query.trim() !== ""
      ? "search"
      : ([...lines].reverse().find((l) => l.kind === "heading" && l.top <= scrollTop + 4)?.section
          .id ?? sections.find((s) => s.emoji.length > 0)?.id);

  useLayoutEffect(() => {
    if (!focusGrid.current) return;
    grid.current?.querySelector<HTMLElement>('[tabindex="0"]')?.focus({ preventScroll: true });
  }, [focus, scrollTop, sections]);

  function scrollToIndex(index: number) {
    const pos = positions[index];
    const el = scroller.current;
    if (!pos || !el) return;
    const top = lines[pos.line]?.top ?? 0;
    if (top < el.scrollTop) el.scrollTop = Math.max(0, top - HEADING);
    else if (top + ROW > el.scrollTop + el.clientHeight) el.scrollTop = top + ROW - el.clientHeight;
    setScrollTop(el.scrollTop);
  }

  function moveTo(index: number) {
    const next = Math.max(0, Math.min(flat.length - 1, index));
    focusGrid.current = true;
    setFocus(next);
    setHover(null);
    scrollToIndex(next);
  }

  function rowStep(delta: number): number {
    const pos = positions[focus];
    if (!pos) return focus;
    // The same column in the next or previous row, across section headings.
    let line = pos.line + delta;
    while (lines[line]?.kind === "heading") line += delta;
    const target = lines[line];
    if (!target || target.kind !== "row") return focus;
    const column = Math.min(pos.column, target.cells.length - 1);
    return positions.findIndex((p) => p.line === line && p.column === column);
  }

  function pick(emoji: Emoji, keepOpen: boolean) {
    const seq = withTone(emoji, tone);
    if (disabled?.(seq)) return;
    onPick(seq, keepOpen);
  }

  function onGridKey(event: KeyboardEvent<HTMLDivElement>) {
    const page = Math.max(1, Math.floor(viewport / ROW) - 1);
    const keys: Record<string, () => void> = {
      ArrowRight: () => {
        moveTo(focus + 1);
      },
      ArrowLeft: () => {
        moveTo(focus - 1);
      },
      ArrowDown: () => {
        moveTo(rowStep(1));
      },
      ArrowUp: () => {
        moveTo(rowStep(-1));
      },
      Home: () => {
        moveTo(0);
      },
      End: () => {
        moveTo(flat.length - 1);
      },
      PageDown: () => {
        moveTo(focus + page * COLUMNS);
      },
      PageUp: () => {
        moveTo(focus - page * COLUMNS);
      },
      Enter: () => {
        if (focused) pick(focused, event.shiftKey);
      },
    };
    const action = keys[event.key];
    if (action) {
      event.preventDefault();
      action();
      return;
    }
    // Typing a letter moves to the search field with that letter (FR-27.13).
    if (
      event.key.length === 1 &&
      /\p{L}|\p{N}/u.test(event.key) &&
      !event.ctrlKey &&
      !event.metaKey
    ) {
      event.preventDefault();
      focusGrid.current = false;
      setQuery((q) => q + event.key);
      search.current?.focus();
    }
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (query !== "") {
      changeQuery("");
      search.current?.focus();
    } else onClose();
  }

  function changeQuery(next: string) {
    const el = scroller.current;
    if (query === "" && next !== "") savedScroll.current = el?.scrollTop ?? 0;
    setQuery(next);
    setFocus(0);
    // Clearing the search returns to the scroll position before (FR-27.12).
    const top = next === "" ? savedScroll.current : 0;
    requestAnimationFrame(() => {
      if (scroller.current) scroller.current.scrollTop = top;
      setScrollTop(top);
    });
  }

  function jump(id: Section["id"]) {
    const line = lines.find((l) => l.kind === "heading" && l.section.id === id);
    if (!line || !scroller.current) return;
    scroller.current.scrollTop = line.top;
    setScrollTop(line.top);
    focusGrid.current = false;
    const first = line.section.emoji[0];
    setFocus(first ? flat.indexOf(first) : 0);
  }

  const name = (e: Emoji) => emojiName(withTone(e, tone), language);
  const sectionLabel = (id: Section["id"]) =>
    id === "search" ? t("emoji.searchResults") : t(`emoji.categories.${id}`);
  const results =
    query.trim() === ""
      ? ""
      : flat.length === 0
        ? t("emoji.noResults")
        : t("emoji.found", { count: flat.length });

  // The panel only routes Escape; every control inside is reachable by keyboard.
  /* eslint-disable jsx-a11y/no-noninteractive-element-interactions */
  return (
    <div
      className={`emoji-picker ${className ?? ""}`}
      role="dialog"
      aria-label={t("emoji.button")}
      onKeyDown={onKeyDown}
    >
      {/* eslint-enable jsx-a11y/no-noninteractive-element-interactions */}
      <input
        ref={search}
        className="emoji-picker__search"
        type="search"
        placeholder={t("emoji.search")}
        aria-label={t("emoji.search")}
        value={query}
        // A render while the search has the focus must not hand it back to the grid.
        onFocus={() => {
          focusGrid.current = false;
        }}
        onChange={(event) => {
          changeQuery(event.target.value);
        }}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown" || (event.key === "Enter" && flat.length > 0)) {
            event.preventDefault();
            if (event.key === "Enter" && flat[0]) pick(flat[0], event.shiftKey);
            else moveTo(0);
          }
        }}
      />
      <div className="emoji-picker__tabs" role="tablist" aria-label={t("emoji.categoriesLabel")}>
        {sections
          .filter((s) => s.id !== "search" && s.emoji.length > 0)
          .map((s) => (
            <button
              key={s.id}
              type="button"
              role="tab"
              aria-selected={activeSection === s.id}
              aria-label={sectionLabel(s.id)}
              data-tooltip={sectionLabel(s.id)}
              className="emoji-picker__tab"
              onClick={() => {
                jump(s.id);
              }}
            >
              <EmojiImage emoji={s.id === "recent" ? "🕘" : (s.emoji[0]?.seq ?? "")} />
            </button>
          ))}
      </div>
      <div
        ref={scroller}
        className="emoji-picker__scroll"
        onScroll={(event) => {
          setScrollTop(event.currentTarget.scrollTop);
          setViewport(event.currentTarget.clientHeight);
        }}
      >
        {flat.length === 0 ? <p className="emoji-picker__empty">{t("emoji.noResults")}</p> : null}
        <div
          ref={grid}
          role="grid"
          tabIndex={-1}
          aria-label={t("emoji.button")}
          aria-rowcount={lines.length}
          className="emoji-picker__grid"
          style={{ height }}
          onKeyDown={onGridKey}
        >
          {visible.map((line) => {
            const index = lines.indexOf(line);
            if (line.kind === "heading") {
              return (
                <div
                  key={`h-${line.section.id}`}
                  role="row"
                  aria-rowindex={index + 1}
                  className="emoji-picker__heading"
                  style={{ top: line.top }}
                >
                  <span role="columnheader">{sectionLabel(line.section.id)}</span>
                </div>
              );
            }
            const offset = line.cells[0] ? flat.indexOf(line.cells[0]) : 0;
            return (
              <div
                key={`r-${line.section.id}-${String(line.first)}`}
                role="row"
                aria-rowindex={index + 1}
                className="emoji-picker__row"
                style={{ top: line.top }}
              >
                {line.cells.map((emoji, column) => {
                  const flatIndex = offset + column;
                  const seq = withTone(emoji, tone);
                  const reason = disabled?.(seq) ?? null;
                  return (
                    <button
                      key={emoji.seq}
                      type="button"
                      role="gridcell"
                      tabIndex={flatIndex === focus ? 0 : -1}
                      aria-label={name(emoji)}
                      aria-disabled={reason !== null || undefined}
                      data-tooltip={reason ?? undefined}
                      className="emoji-picker__cell"
                      onFocus={() => {
                        setFocus(flatIndex);
                      }}
                      onMouseEnter={() => {
                        setHover(emoji);
                      }}
                      onMouseLeave={() => {
                        setHover(null);
                      }}
                      onClick={(event: MouseEvent) => {
                        pick(emoji, event.shiftKey);
                      }}
                    >
                      <EmojiImage emoji={seq} />
                    </button>
                  );
                })}
              </div>
            );
          })}
        </div>
      </div>
      <p className="visually-hidden" role="status">
        {results}
      </p>
      <div className="emoji-picker__footer">
        {/* The preview repeats the focused cell's name, so it is hidden from screen readers. */}
        <div className="emoji-picker__preview" aria-hidden="true">
          {preview ? (
            <>
              <EmojiImage emoji={withTone(preview, tone)} />
              <span className="emoji-picker__preview-text">
                <span className="emoji-picker__preview-name">{name(preview)}</span>
                <span className="emoji-picker__preview-code">:{preview.shortcode}:</span>
              </span>
            </>
          ) : null}
        </div>
        <div className="emoji-picker__tones" role="radiogroup" aria-label={t("emoji.skinTone")}>
          {TONE_SWATCHES.map((swatch, i) => (
            <button
              key={swatch}
              type="button"
              role="radio"
              aria-checked={tone === i}
              aria-label={i === 0 ? t("emoji.noSkinTone") : toneName(i as SkinTone, language)}
              className="emoji-picker__tone"
              onClick={() => {
                void setSkinTone(i as SkinTone).catch((error: unknown) => {
                  console.error("saving the skin tone failed", error);
                });
              }}
            >
              <EmojiImage emoji={swatch} />
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
