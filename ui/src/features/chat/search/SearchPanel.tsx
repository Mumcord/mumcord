/**
 * Message search beside the message list (spec 16 section 5.2). Typing searches this device at
 * once; history bots are asked only on an explicit click or Enter, because the query then
 * leaves the device (QA-16.19). Excerpts and context are shown as plain text.
 */
import {
  Fragment,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { useTranslation } from "react-i18next";
import { getApi, type Conversation } from "../../../api";
import type {
  LocalSearchHit,
  RemoteSearchHit,
  SearchContextMessage,
  SearchCursor,
  SearchHolder,
} from "../../../bindings/commands";
import { revealMessage } from "../reveal";
import { htmlToText } from "../sanitize";
import { checkQuery, highlightParts, mergeHits, type SearchRow } from "./searchModel";
import "./search.css";

/** Typing pause before the local search runs. */
const DEBOUNCE_MS = 250;
/** After this long without an answer the engine has fallen back to plugin data (FR-16.10). */
const LINK_WAIT_MS = 5000;

type Remote =
  | { kind: "idle" }
  | { kind: "asking"; slow: boolean }
  | {
      kind: "done";
      sources: { holder: number; holderName: string; hits: RemoteSearchHit[]; more: boolean }[];
      failed: string[];
    };

type Context =
  | { kind: "loading"; row: Extract<SearchRow, { kind: "remote" }> }
  | { kind: "shown"; row: Extract<SearchRow, { kind: "remote" }>; messages: SearchContextMessage[] }
  | { kind: "failed"; row: Extract<SearchRow, { kind: "remote" }> };

export type SearchPanelProps = {
  serverId: number;
  conversation: Conversation;
  onClose: () => void;
};

function Highlighted({ text, terms }: { text: string; terms: readonly string[] }) {
  return (
    <>
      {highlightParts(text, terms).map((part, i) =>
        part.match ? (
          <mark key={i} className="chat-search__mark">
            {part.text}
          </mark>
        ) : (
          <Fragment key={i}>{part.text}</Fragment>
        ),
      )}
    </>
  );
}

export function SearchPanel({ serverId, conversation, onClose }: SearchPanelProps) {
  const { t, i18n } = useTranslation("chat");
  const [query, setQuery] = useState("");
  const [local, setLocal] = useState<LocalSearchHit[]>([]);
  const [next, setNext] = useState<SearchCursor | null>(null);
  const [indexComplete, setIndexComplete] = useState(true);
  const [searched, setSearched] = useState(false);
  const [holders, setHolders] = useState<SearchHolder[]>([]);
  const [remote, setRemote] = useState<Remote>({ kind: "idle" });
  const [context, setContext] = useState<Context | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const channelId = conversation.kind === "channel" ? conversation.channelId : null;
  const check = useMemo(() => checkQuery(query), [query]);
  const terms = check.kind === "ok" ? check.terms : [];
  const holderNames = holders.map((h) => h.name).join(", ");

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  useEffect(() => {
    if (channelId === null) return;
    getApi()
      .historySearchHolders(serverId, channelId)
      .then(setHolders)
      .catch((error: unknown) => {
        console.error("Finding history bots failed", error);
      });
  }, [serverId, channelId]);

  // A new query searches this device again after a typing pause.
  useEffect(() => {
    if (check.kind !== "ok") return;
    let stale = false;
    const timer = window.setTimeout(() => {
      getApi()
        .historySearchLocal(serverId, conversation, query, null)
        .then((page) => {
          if (stale) return;
          setLocal(page.hits);
          setNext(page.next);
          setIndexComplete(page.indexComplete);
          setSearched(true);
        })
        .catch((error: unknown) => {
          console.error("Searching this device failed", error);
        });
    }, DEBOUNCE_MS);
    return () => {
      stale = true;
      window.clearTimeout(timer);
    };
  }, [serverId, conversation, query, check.kind]);

  const askBots = useCallback(
    (before: number | null) => {
      if (channelId === null || check.kind !== "ok" || holders.length === 0) return;
      const previous = remote.kind === "done" && before !== null ? remote.sources : [];
      setRemote({ kind: "asking", slow: false });
      const slowTimer = window.setTimeout(() => {
        setRemote((r) => (r.kind === "asking" ? { kind: "asking", slow: true } : r));
      }, LINK_WAIT_MS);
      getApi()
        .historySearchRemote(serverId, channelId, query, before)
        .then((results) => {
          const failed: string[] = [];
          const sources = results.flatMap((r) => {
            if (r.outcome.kind !== "hits") {
              failed.push(r.holder.name);
              return [];
            }
            const earlier = previous.find((p) => p.holder === r.holder.session)?.hits ?? [];
            return [
              {
                holder: r.holder.session,
                holderName: r.holder.name,
                hits: [...earlier, ...r.outcome.hits],
                more: r.outcome.more,
              },
            ];
          });
          setRemote({ kind: "done", sources, failed });
        })
        .catch((error: unknown) => {
          console.error("Searching history bots failed", error);
          setRemote({ kind: "done", sources: [], failed: holders.map((h) => h.name) });
        })
        .finally(() => {
          window.clearTimeout(slowTimer);
        });
    },
    [channelId, check.kind, holders, query, remote, serverId],
  );

  const rows = useMemo(
    () => mergeHits(local, remote.kind === "done" ? remote.sources : []),
    [local, remote],
  );
  const sources = remote.kind === "done" ? remote.sources : [];
  const remoteMore = sources.some((s) => s.more);

  const loadMore = () => {
    if (next !== null) {
      getApi()
        .historySearchLocal(serverId, conversation, query, next)
        .then((page) => {
          setLocal((hits) => [...hits, ...page.hits]);
          setNext(page.next);
        })
        .catch((error: unknown) => {
          console.error("Searching this device failed", error);
        });
    }
    if (remoteMore) {
      const oldest = Math.min(...sources.flatMap((s) => s.hits.map((h) => h.sentAtMs ?? Infinity)));
      askBots(Number.isFinite(oldest) ? oldest : null);
    }
  };

  const open = (row: SearchRow) => {
    if (row.kind === "local") {
      revealMessage(row.hit.messageId);
      return;
    }
    if (channelId === null) return;
    setContext({ kind: "loading", row });
    getApi()
      .historySearchContext(serverId, channelId, row.holder, row.hit.refKey, row.hit.sentAtMs)
      .then((messages) => {
        setContext({ kind: "shown", row, messages });
      })
      .catch((error: unknown) => {
        console.error("Loading the context of a hit failed", error);
        setContext({ kind: "failed", row });
      });
  };

  /** Escape leaves the context view first, then closes the panel. */
  const onEscape = (event: KeyboardEvent) => {
    if (event.key !== "Escape") return;
    event.stopPropagation();
    if (context) setContext(null);
    else onClose();
  };

  /** Arrow keys move between the results. */
  const onHitKey = (event: KeyboardEvent<HTMLButtonElement>) => {
    onEscape(event);
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const items = [...(listRef.current?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    const at = items.indexOf(event.currentTarget);
    const to = event.key === "ArrowDown" ? at + 1 : at - 1;
    items[Math.max(0, Math.min(items.length - 1, to))]?.focus();
    event.preventDefault();
  };

  const when = (iso: string) =>
    new Date(iso).toLocaleString(i18n.language, { dateStyle: "medium", timeStyle: "short" });

  let status: string;
  if (channelId === null) status = t("search.privateOnly");
  else if (holders.length === 0) status = t("search.noBot");
  else if (remote.kind === "asking")
    status = remote.slow
      ? t("search.askingSlow", { name: holderNames })
      : t("search.asking", { name: holderNames });
  else if (remote.kind === "done" && remote.failed.length > 0)
    status = t("search.noAnswer", { name: remote.failed.join(", ") });
  else if (remote.kind === "done") status = t("search.done", { name: holderNames });
  else status = "";

  return (
    <section className="chat-search" aria-label={t("search.label")}>
      <div className="chat-search__head">
        <input
          ref={inputRef}
          className="chat-search__input"
          type="search"
          value={query}
          placeholder={t("search.placeholder")}
          aria-label={t("search.placeholder")}
          onChange={(e) => {
            // A new query forgets the results of the old one, the remote part too.
            setQuery(e.target.value);
            setRemote({ kind: "idle" });
            setContext(null);
            setLocal([]);
            setNext(null);
            setSearched(false);
          }}
          onKeyDown={(e) => {
            onEscape(e);
            if (e.key === "Enter" && remote.kind === "idle") askBots(null);
          }}
        />
        <button
          type="button"
          className="chat-search__close"
          onKeyDown={onEscape}
          aria-label={t("search.close")}
          data-tooltip={t("search.close")}
          onClick={onClose}
        >
          ×
        </button>
      </div>
      <div className="chat-search__status" role="status" aria-live="polite">
        {status}
        {channelId !== null &&
          holders.length > 0 &&
          remote.kind === "idle" &&
          check.kind === "ok" && (
            <button
              type="button"
              className="chat-search__link"
              onKeyDown={onEscape}
              onClick={() => {
                askBots(null);
              }}
            >
              {t("search.askBot", { name: holderNames })}
            </button>
          )}
        {remote.kind === "done" && remote.failed.length > 0 && (
          <button
            type="button"
            className="chat-search__link"
            onKeyDown={onEscape}
            onClick={() => {
              askBots(null);
            }}
          >
            {t("search.retry")}
          </button>
        )}
        {!indexComplete && <p className="chat-search__hint">{t("search.indexing")}</p>}
      </div>
      {context ? (
        <div className="chat-search__context">
          <button
            type="button"
            className="chat-search__link"
            onKeyDown={onEscape}
            onClick={() => {
              setContext(null);
            }}
          >
            {t("search.back")}
          </button>
          <p className="chat-search__hint">
            {t("list.syncedFrom", { name: context.row.holderName })}
          </p>
          {context.kind === "loading" && <p className="chat-search__hint">{t("search.loading")}</p>}
          {context.kind === "failed" && (
            <p className="chat-search__hint">
              {t("search.noAnswer", { name: context.row.holderName })}
            </p>
          )}
          {context.kind === "shown" && (
            <ol className="chat-search__messages" aria-label={t("search.contextLabel")}>
              {context.messages.map((m, i) => (
                <li
                  key={i}
                  className={
                    m.hit
                      ? "chat-search__message chat-search__message--hit"
                      : "chat-search__message"
                  }
                >
                  <span className="chat-search__meta">
                    {m.senderName} · {when(m.sentAt)}
                  </span>
                  <span className="chat-search__excerpt">
                    {m.hit ? (
                      <Highlighted text={htmlToText(m.body)} terms={terms} />
                    ) : (
                      htmlToText(m.body)
                    )}
                  </span>
                </li>
              ))}
            </ol>
          )}
        </div>
      ) : (
        <>
          {check.kind === "tooShort" && query.trim() !== "" && (
            <p className="chat-search__hint">{t("search.tooShort")}</p>
          )}
          {check.kind === "tooLong" && <p className="chat-search__hint">{t("search.tooLong")}</p>}
          {searched && rows.length === 0 && remote.kind !== "asking" && (
            <p className="chat-search__hint">{t("search.empty")}</p>
          )}
          {rows.length > 0 && (
            <ul ref={listRef} className="chat-search__results" aria-label={t("search.results")}>
              {rows.map((row) => (
                <li key={row.key}>
                  <button
                    type="button"
                    className="chat-search__hit"
                    onKeyDown={onHitKey}
                    onClick={() => {
                      open(row);
                    }}
                  >
                    <span className="chat-search__meta">
                      {row.hit.senderName} · {when(row.hit.sentAt)}
                    </span>
                    <span className="chat-search__excerpt">
                      <Highlighted text={row.hit.excerpt} terms={terms} />
                    </span>
                    {row.kind === "remote" && (
                      <span className="chat-search__label">
                        {t("list.syncedFrom", { name: row.holderName })}
                      </span>
                    )}
                  </button>
                </li>
              ))}
            </ul>
          )}
          {(next !== null || remoteMore) && (
            <button
              type="button"
              className="chat-search__link"
              onKeyDown={onEscape}
              onClick={loadMore}
            >
              {t("search.more")}
            </button>
          )}
        </>
      )}
    </section>
  );
}
