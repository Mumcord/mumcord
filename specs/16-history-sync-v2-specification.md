# Mumcord · Feature 16 – History sync v2 (fast link, paging, search, changes list) · Specification

> Status: Draft for product-owner review (open questions in section 13) · As of: 2026-12-03 (amended by spec 21 section 14)
> Sources: issue #970 ("Fast chat history sync between clients and from mumbot: direct or relay, beyond 7 days, with search"); Mumcord/mumbot#89 (unlimited retention, load and search older messages), Mumcord/mumbot#90 (bot backfill over protocol v1, built), Mumcord/mumbot#91 (edit and delete, synchronized).
> Builds on: `specs/01-foundation-specification.md` (FR-1.60 … FR-1.60g, FR-1.74, QA.48, QA.49, §15 addendum), `docs/history-sync.md` (locked channels, password proof, image references), `specs/04-mumpeer-relay-specification.md` (connection modes, relay), `specs/07-file-sharing-screenshare-specification.md` (relay uses), `specs/12-ssd-write-reduction-specification.md` (write rules). All decisions there stay valid unless this spec says otherwise.
> Numbering: file number 16 → requirement IDs `FR-16.x`, acceptance criteria `AC-16.x`, decisions `QA-16.x`, open questions `OQ-16.x`, requirements on mumbot `MB-x`, on mumpeer `MP-x`. Base branch: `milestone/0.11.0`.

## 1. Goal & context

A Mumble server keeps no chat history. Mumcord fills the gap by asking other Mumcord clients, or the optional history bot (mumbot), for the messages a person missed. Today this has three hard limits:

- **It is slow.** Everything travels as Mumble plugin data: packets of at most 1000 bytes at about 3 packets per second (`crates/engine/src/history_sync/core.rs:76-77`), so roughly 3 KB per second. One answer is capped at 256 KiB (`core.rs:66`) and 500 messages (`wire.rs:36`).
- **It stops at 7 days.** The requester never asks further back (`core.rs:47`, `sync_floor` at `core.rs:1511`) and the holder never answers further back (`core.rs:1106`). The bot therefore keeps at most 7 days (mumbot `specs/04-history-specification.md` FR-4.2, FR-4.7).
- **There is no search** and no way to learn that a message was edited or deleted.

This feature gives history sync a second, fast path over the peer-to-peer link that images, files and screen sharing already use, removes the 7-day limit for requesters and for history bots (a Mumcord client keeps sharing at most 7 days, QA-16.22), adds search of older messages on the holder, and adds the "changes" request that the later edit/delete feature (mumbot#91) needs. The bot is treated as one more holder: the same code asks a person's client and the bot.

In one sentence for the product view: **"Load earlier" and search work as far back as a history bot on the server shares them (people's own clients share their last 7 days), quickly when a direct or relayed link is allowed, slowly but still correctly when it is not, and nothing changes on the Mumble server.**

### 1.1 How it works today (verified)

| Topic | Today | Where |
|---|---|---|
| Transport | Plugin data, data id `mumcord.history`, packet version 1 | `crates/engine/src/history_sync/wire.rs:29-32` |
| Flow | `areq` → `avail`, `hreq` → `hashes`, `get` → `part`; `deny`; `chal`/`proof` for locked channels | `wire.rs:7-17`, `docs/history-sync.md` |
| Limits | 500 messages per request, 7 days, 8 KiB per body, 256 KiB per answer, 3 holders, 3 open answers | `wire.rs:36`, `core.rs:47`, `core.rs:60-66` |
| Rate limits | One request per person per 5 s (burst 6); 3 packets/s out (burst 10) | `core.rs:72-77` |
| Versioning rule | Additions keep `v: 1`; a breaking change gets a new data id | `wire.rs:30-32` |
| Message identity | None. De-duplication by an 8-byte SHA-1 content hash over channel, sender, send second and normalized text (±1 s), plus sender-and-text within 5 s | `hash.rs:1-58`, `core.rs:50` |
| Trust | Nothing is signed. A synced message is stored with the holder's name (`synced_from`) and shown as coming from that person's history | `crates/store/src/db.rs:216`, `crates/store/src/synced.rs` |
| Who may receive | Requester is in the channel or listens to it; only the time before it received the channel live; locked channels only inside, with the HMAC password proof | `core.rs:1095-1109`, `proof.rs`, `docs/history-sync.md` |
| User settings | `history_sharing`, `history_max_age_days`, `offer_full_images`, `load_full_images`; per server `save_history` | `crates/store/src/settings.rs:791-812`, `crates/store/src/servers.rs:23` |
| Images in history | Hash references in the body (hello feature `histimg`), fetched one at a time, 10.5 s apart, over P2P stream kind 1 or plugin data | `images.rs:22`, `fetch.rs:31`, `docs/history-sync.md` |
| Fast link | QUIC with mutual TLS pinned to the Mumble certificate hashes; stream kinds 1–5 (image, screen, file, plugin data, camera); relay uses `img`, `file`, `scr`, `plg`, `cam` | `crates/p2p/src/tls.rs`, `crates/engine/src/p2p.rs:47-66`, `crates/p2p/src/peer.rs:58-70` |
| Link choice | `p2p_mode` (direct+relay, relay first = default, direct only, relay only, off), per-server override, consent `allow_direct_connections` | `settings.rs:522-532`, `settings.rs:847`, `servers.rs:69-76`, `crates/engine/src/p2p.rs:299` |
| Relay | mumpeer, announced by mumbot's `peer` module over plugin data `mumcord.peer`; per-use allow list | `crates/p2p/src/relay.rs`, `crates/p2p/src/peer.rs:155-176` |
| Bot | Speaks v1 as holder; backfills as requester (spec 06 on `origin/feat/history-backfill`). No QUIC endpoint (no `quinn` dependency) | mumbot `src/history/`, `Cargo.toml` |
| Store | Table `chat_message` without full-text index and without edited/deleted columns; `history_cleared` remembers "clear history" | `db.rs:91-102`, `db.rs:267` |
| UI | "Load earlier messages" button in the message list; no message search (Ctrl+K / Ctrl+F is the existing app search) | `ui/src/features/chat/MessageList.tsx:1050`, `ui/src/bindings/commands.ts:2890` |

## 2. Scope

### 2.1 In scope

- History protocol **v2**: paging without a time limit, search, changes list, image bytes; carried over the fast link and, with small limits, over plugin data.
- A new peer-to-peer use **History** (stream kind 6, relay use `hist`) that follows `p2p_mode`, the per-server override and the direct-connection consent exactly like images.
- Removal of the 7-day limit on the requesting side of protocol v1, so paging reaches as far back as a holder answers, also over the slow path and with holders that do not speak v2. A Mumcord client that answers keeps its 7-day limit (QA-16.22); a history bot answers as far back as its operator allows.
- Local storage changes: a stable message reference, markers for deleted and edited messages, a sync cursor per holder, a local full-text index.
- Chat UI: "Load earlier" states, a message search panel that shows local and remote hits.
- A requirement list for mumbot and mumpeer (their own specs follow in their repositories).

### 2.2 Out of scope / later

- **Editing and deleting messages** as a feature: the UI, live notices to people who are online, who may edit or delete what, moderation rights, and how a client decides to trust a change. That is its own spec (mumbot#91). This spec only defines the request and answer for the changes list and the stored markers.
- Anything on the Mumble server. No server plugin, no config change, no minimum server version change.
- Signing messages or end-to-end encrypting the plugin-data path.
- Syncing or remotely searching private chats. They are never shared (unchanged).
- Re-downloading shared files (spec 07) from history. A file card syncs as message text as today; holders do not store file contents.
- Full-size originals from the bot. The bot holds what it saw on the wire (the thumbnail in the message); the original stays with its sender (FR-1.60c).
- Searching several channels at once, search filters (by person, by date), and jumping from a remote hit into the main chat list at that position (see OQ-16.5).
- The bot using v2 as a requester for its own backfill. It keeps v1 (mumbot spec 06); switching is a later mumbot decision.
- Mobile apps. They reuse the engine later; no mobile UI here.

## 3. Roles & permissions

| Role | Action | Enforced by |
|---|---|---|
| Any user (requester) | Load earlier messages, search a channel, fetch the changes list | The **holder**, by the rules of section 4.6; the requester's client also refuses to ask where it may not |
| Any user (holder) | Answer others from the own stored history while "Share history" is on | Own client |
| Bot operator | Decide what the bot records, how long it keeps it, how far back people may read, whether the bot accepts direct connections | mumbot configuration |
| Relay operator | Allow or forbid the use `hist` on the relay, set its limits | mumpeer configuration |
| Mumble server admin | Nothing new. Channel ACLs and passwords decide who is in a channel, which is what holders check | Standard Mumble server |

The Mumble server sees ordinary plugin data messages with ids it does not interpret, as today. No ACL, group or permission bit is added or needed.

## 4. Functional requirements

### 4.1 Versions and detection

- **FR-16.1** Protocol v1 (`mumcord.history`) stays exactly as it is on the wire. It remains the discovery step (who holds what) and the slow path for loading messages.
- **FR-16.2** Protocol v2 is a new message set with packet version `v: 2`. A program that speaks it announces the hello feature `hist2`. `hist2` is sent only by programs that also answer v1 as a holder. The hello feature list has room for it (14 of 16 used, `crates/engine/src/mumcord.rs:41-57`).
- **FR-16.3** v2 messages are sent only to sessions that announced `hist2`, never broadcast. Everyone else is asked with v1 only. A v2 holder keeps answering v1 requests from older requesters.
- **FR-16.4** v2 has two carriers with the same messages:
  - **Fast:** a stream of kind 6 (`STREAM_HISTORY`) on the peer-to-peer connection.
  - **Slow:** plugin data with the new data id `mumcord.history2` (the rule "a breaking change gets a new data id", `wire.rs:30-32`).
- **FR-16.5** Unknown fields in v2 messages are ignored; unknown request kinds are answered with `deny` reason `unsupported`. Later additions keep `v: 2`.

### 4.2 Choosing the link

- **FR-16.6** A new peer-to-peer use **History**: stream kind `6`, relay use `History` with wire name `hist` (mumpeer name `history`). It is mapped in `stream_use` (`crates/engine/src/p2p.rs:57`) like the existing kinds, so every rule of `p2p_mode`, the per-server override and the consent applies without a history-specific copy.
- **FR-16.7** Discovery does not change: the requester sends the v1 `areq`, holders answer `avail`. Whether a holder speaks v2 is read from its hello (`hist2`); whether a fast link is possible is decided by the existing peer-to-peer offer and answer (`route`, `p2p.rs:287`). The availability answer does not advertise the link. *Why:* one place decides the link for every feature; a second announcement could disagree with it.
- **FR-16.8** Behaviour per effective mode, for a holder that announced `hist2` and `p2p`:

  | Mode | Server announces a relay that allows `hist` | No relay, or the relay does not allow `hist` |
  |---|---|---|
  | Direct first, relay as fallback (`direct_relay`) | direct, then relay, then slow path | direct, then slow path |
  | Relay first (`relay_first`, default) | relay, then slow path | as the existing features behave there (spec 04 FR-4.4), then slow path |
  | Direct only (`direct_only`) | direct, then slow path | direct, then slow path |
  | Relay only (`relay_only`) | relay, then slow path | slow path |
  | Off (`off`) | slow path | slow path |

  "Direct" always includes the consent rule of FR-16.9. A relay that does not list `hist` is treated exactly as the existing features treat a relay that does not list their use (`RelayAnnouncement::allows`, `crates/p2p/src/peer.rs:171`).
- **FR-16.9** Consent: the direct-connection question is never shown by background work. The automatic sync on joining or following a channel, the changes request and image loading for synced messages use `ConsentPrompt::Never`; "Load earlier" and a search the user starts use `ConsentPrompt::Allowed` (`p2p.rs:115-121`), exactly like synced images today (`fetch.rs:108-112`). While the consent is undecided or "no", only the relay is used; without one the slow path is used.
- **FR-16.10** Timeouts: a request uses an already open connection at once. Otherwise the link is started and the request waits at most **5 s** for it. If the link is not up by then (no answer, direct path failed, relay busy, consent question still open), the request runs on the slow path. The connection attempt continues in the background; later requests use the link once it is open. A request never switches carrier while it runs.
- **FR-16.11** If a stream breaks mid-request, what arrived is kept, and the rest is asked again once: on a new stream if the connection is still open, else on the slow path.
- **FR-16.12** History uses the shared connection of a pair of users (spec 04 FR-4.18) and never opens a second one. It counts as a use that keeps the connection open only while a request runs; an idle history link closes with the existing idle time.
- **FR-16.13** The link is shown where the existing features show theirs (connection info: direct, relayed, "IP visible"). No new indicator is invented.

### 4.3 Loading messages (paging)

- **FR-16.14** The requester no longer limits the range to 7 days. The oldest time it asks for is only bounded by the automatic deletion setting (`history_max_age_days`) and by "clear history" (`history_cleared`), as `sync_floor` already does for those two. `MAX_AGE_MS` is removed from `sync_floor`. The holder's clamp (`core.rs:1106`) stays.
- **FR-16.15** A Mumcord client that answers shares at most the last **7 days**, exactly as today, on both carriers and for every v2 request (QA-16.22). Its own automatic deletion (`history_max_age_days`) bounds it further, because deleted messages cannot be shared. Only a history bot answers further back: as far as its operator allows (MB-2).
- **FR-16.16** One page is at most **500 messages**, on both paths. Joining or following a channel loads the newest page before the moment the person started receiving the channel live (unchanged). "Load earlier" loads the next page ending at the engine's cursor for that channel: the engine remembers per channel, while the channel is received live, where the page of a holder that has more ended, and asks for the range below it. The cursor is not taken from the oldest message shown, so pages follow each other without gaps whatever is already stored or shown. A page that brought nothing new is followed by the next one right away.
- **FR-16.17** Order of holders for one page: at most 3 holders (`MAX_HOLDERS`), largest offer first, holders with an open or possible fast link before slow ones. Fast holders are asked one after another with `list` and `get` (FR-16.27, FR-16.28); what one holder delivered is subtracted before the next is asked. Holders reachable only by the slow path are then asked with the unchanged v1 flow for what is still missing.
- **FR-16.18** "Load earlier" ends with a clear state (section 5.1) when no holder that is online offers anything older. A holder says so itself with `more: false` and its `floor` (FR-16.27).
- **FR-16.19** Client holders of every version clamp to 7 days and 500 messages per page; bots before MB-1 do too. Against them paging simply ends at their limit, without an error.
- **FR-16.20** Everything received is treated as before: sanitized, de-duplicated (hash ±1 s, and sender plus text within 5 s), stored with the holder's name, inserted by time with a stable scroll position (FR-1.60b).

### 4.4 Wire format v2

**Framing**

- **FR-16.21** Fast carrier (direct and relay): the requester opens a bidirectional stream, sends the kind byte `6`, then one request. The holder answers on the same stream and closes it. A frame is a 4-byte big-endian length followed by one **Bovnar document** (the self-describing format already used for file offers, the media stream description and plugin relay data: `bovnar` workspace dependency, `crates/engine/src/files/offer.rs`, `crates/p2p/src/media/description.rs`, `docs/plugins/peer-data-bovnar.md`, spec 07 FR-7.95). A frame is at most 1 MiB. An answer is one or more frames; the last one carries `last` = true.
- **FR-16.21a** Bovnar conventions, the same as the existing uses follow: every document has the entry `v` (the layout version of v2 history, starting at 1) and the entry `t` (the message type); the other fields named in this section are entries of the document with the short names given here. Where this section writes a field list in braces, it names the entries of a nested set; lists are Bovnar lists; binary fields (reference keys, picture bytes) are byte values, not hex text. Adding an entry is not a new version: a receiver ignores entries it does not know and treats a missing optional entry as absent. `v` is raised only when an existing entry changes its meaning or type or is removed; a receiver drops a document with a higher `v` than it knows and answers a request with `deny` `unsupported`. The length of a frame is checked against the limit of FR-16.43 before anything is decoded; nesting is limited to 32 levels (`bovnar::MAX_DEPTH`); every field is validated (type, length, range) after decoding, and a document that fails is dropped and counted, never partly used.
- **FR-16.22** Slow carrier: the same Bovnar documents. Answers rarely fit one plugin-data packet (1000 bytes), so every document is cut into slices sent as plugin-data packets `{"v":2,"r":<request id>,"i":<chunk>,"last":<bool>}\n<slice>` with data id `mumcord.history2`, each within the server's plugin-data limit and paced like v1 (3 packets/s, round robin per receiver). The envelope of a slice keeps the v1 packet layout (a short JSON line, then raw bytes) on purpose: a slice of a document is not a document itself, and the existing pacing, size arithmetic and packet inspector of the slow path are built on that layout. Only the reassembled payload is decoded as Bovnar, after its total size was checked against FR-16.46.
- **FR-16.23** On the slow carrier only `search`, `changes`, and `list`/`get` for the context of a search hit are allowed, with the small limits of FR-16.46. Loading pages on the slow path stays on v1, whose hash-list flow is built for a slow line. Other v2 requests there are answered with `deny` reason `use-v1`.

**Message reference**

- **FR-16.24** v2 introduces a **message reference** `m`, the stable way to point at a message without ids: a set with `k` (16 bytes) and `ts` (send time in Unix ms as the sender of this reference knows it). `k` is the first 16 bytes of SHA-256 over the domain `mumcord-history-ref-v2`, the channel key, the sender (`cert:<hash>`, or `name:<name>` without a certificate) and the normalized body with images in canonical form (the same input as `text_key`, `hash.rs:47`), each part followed by a zero byte. `k` does not contain the time, because every holder stamps messages with its own clock. The reference is also computed and stored for private chats, with the fixed text `private` as the conversation part (spec 21 FR-21.11); private chats are still never synced, listed or searched remotely.
- **FR-16.25** Two references mean the same message when the channel is the same, `k` is equal and the times differ by at most 5 s (`SKEW_MS`, `core.rs:50`).
- **FR-16.26** Collisions: the same person sending the same text twice within 5 s produces references that match each other. Then a reference applies to the stored copy whose time is nearest; with equal distance, the older one. The copies are indistinguishable in content and author, so the visible result is the same whichever is chosen. An accidental collision of `k` between different texts is not a practical concern (128 bits) and is treated the same way.

**Requests and answers**

| Request `t` | Entries | Answer `t` | Meaning |
|---|---|---|---|
| `list` | `c` channel id, `before` (ms, exclusive), `after` (ms, inclusive, optional), `limit` ≤ 500, `dir` `"back"` (default) or `"fwd"` | `refs` | The references of the holder's messages in the range: the newest `limit` for `back`, the oldest `limit` for `fwd` |
| `get` | `c`, `m`: the list of wanted references | `msgs` | The messages themselves |
| `blob` | `c`, `h` sha256 hex, `n` size | `blob` | The bytes of one picture referenced in a delivered message |
| `search` | `c`, `q` query, `before` (optional), `limit` ≤ 50 | `hits` | Messages that match, newest first |
| `changes` | `c`, `since` `{e: epoch, q: sequence}` or absent, `limit` ≤ 1000 | `changes` | What was edited or deleted since the cursor |
| any | — | `deny` | Refused; `why` is one of `not-allowed`, `locked`, `rate`, `busy`, `too-large`, `use-v1`, `unsupported` |
| (`list`, `search`, `changes` on a locked channel) | — | `chal`, then requester sends `proof` | The password proof of `docs/history-sync.md`, same computation, on the same stream or request id |

- **FR-16.27** `refs`: `n` (count), `more` (older messages exist that this requester may read), `floor` (the oldest send time the holder would give this requester for this channel, or absent when it has no limit; a client holder reports its 7-day limit here), and `m`, the list of `n` references, oldest first. Paging: the next `list` uses `before` = the oldest returned time + 1 ms, so messages sharing that millisecond are listed again and removed as duplicates.
- **FR-16.28** `msgs`: a list of records `{ts, n, h?, b, k?, src, e?}`. `ts`, `n`, `h`, `b`, `k` mean what they mean in v1 (`WireMessage`, `wire.rs:99`); bodies carry image references (`data-mumcord-image`) instead of inline data. `src` is `0` when the holder received the message live itself and `1` when it got it from someone else's history (FR-16.52). `e` is present only for an edited message: `{at: <ms>, k: <reference key of the original text>, rev: <revision>}`, so a requester that holds the original recognises it. A requester that holds the original does not simply replace it: it treats the edited copy by spec 21 FR-21.19 (a first-hand original keeps its text and gets the edit mark; a second-hand one is replaced). The holder is stateless between `list` and `get`: it serves a requested reference only if the access rules allow it at that moment.
- **FR-16.29** `blob`: the bytes of one picture, checked by the requester against hash, size, type and pixel size as today. The grant rule is unchanged: a picture is served only to a requester who was sent a message containing it, for one hour after last use, and only while that message may still be read (`docs/history-sync.md`, `core.rs:80-82`). On the fast link the 10.5 s spacing of `fetch.rs:31` does not apply; pictures are fetched one after another on the open connection. "Load full-size images from others" off still means a manual load.
- **FR-16.30** `hits`: `n`, `more`, and a list of `{m: {k, ts}, n, h?, s}`, newest first. `s` is a plain-text excerpt of at most 300 bytes around the first match (no HTML, no pictures). A hit is not a full message; the full message and its neighbours are loaded with `list` (`dir` `back` and `fwd` around the hit time) and `get`.
- **FR-16.31** `changes`: `e` (the holder's epoch: a random id created with its change log), `next` (the sequence number to ask from next time), `more`, `reset` (true when the requester's epoch was unknown and the list starts from the beginning), and a list of records, oldest change first:
  - deleted: `{q: <sequence>, t: "del", m: {k, ts}, at: <ms>, by: <certificate hash of the author>, rev: <revision>, qk: <quote keys>}`
  - edited: `{q: <sequence>, t: "edit", m: {k, ts}, at: <ms>, by: <certificate hash of the author>, rev: <revision>, qk: <quote keys>, b: <new body, absent outside the holder's time limit (FR-16.42)>}`

  `m` always references the message **as originally sent**, also after several edits. `by` is always present: it is the certificate hash of the message's author, who made the change. `rev` is the revision of the change (spec 21 FR-21.25) and `qk` the list of at most 8 quote keys of earlier versions (FR-21.40, 16 bytes each). A log holds at most one edit record per message, the newest: a newer revision replaces the older record and gets a new sequence number. A holder lists only changes it verified itself as author-verified (spec 21 FR-21.21: its own, and those it witnessed live from the author); second-hand records are never passed on, and changes of guests without a certificate are never listed (FR-21.22). The sequence number rises by one per change in the holder's log and is never reused within an epoch. A time-based "since" is deliberately not used: holders' clocks differ.

### 4.5 Search

- **FR-16.32** Query rules, identical on every holder and for the local search: the query is split at whitespace into at most 8 terms; each term has at least 3 characters; the whole query is at most 128 bytes. A message matches when its plain text (the normalization of `hash.rs`, case folded) contains **every** term as a substring. No operators, no wildcards, no regular expressions. *Why substrings:* it works in every language Mumcord ships, including those without spaces between words, and needs no language-specific word rules.
- **FR-16.33** The holder runs the search on its own data and returns only hits (FR-16.30). It applies the access rules of section 4.6 for the channel before searching and searches only the time range the requester may read. A search in a channel the requester may not read is refused with `deny` exactly as a `list` for that channel would be; it never returns hits, excerpts or a hit count.
- **FR-16.34** Holders asked: history bots only (hello `bot` object listing the `history` module), at most 2 per search. A search query is never sent to another person's client, and a Mumcord client refuses a `search` request with `deny` `unsupported` (QA-16.24). Without a history bot only this device is searched. The search panel names who is asked.
- **FR-16.35** Search works on the slow carrier with the limits of FR-16.46. The UI says that it is slower there.
- **FR-16.36** The query text is personal data: it is never logged, neither by the requester nor by the holder (counts and errors only), and never stored by the holder.
- **FR-16.37** Remote hits and the context loaded for them are shown in the search panel and kept in memory only. They are not written into the local history, because a block of old messages with a gap to the loaded history would make "Load earlier" skip the gap. Messages reach the local history only through paging (section 4.3).

### 4.6 Access rules and limits

- **FR-16.38** Every rule of today applies to every v2 request, on both carriers, checked per request and again before sending content:
  - the holder's "Share history" switch is on (a bot: the channel is recorded);
  - channel messages only, never private chats;
  - the requester receives the channel live right now (is in it or listens to it) and gets only messages from before the moment it started to, as seen by the holder;
  - a locked channel only for a requester physically inside it, with the password proof when the holder holds access tokens, and the holder's own Enter permission confirmed (`docs/history-sync.md`);
  - an open answer ends when the requester leaves the channel or the server.
- **FR-16.39** The requester is identified by its Mumble session. On the fast link the connection's client certificate must match the certificate hash the server reports for that session (the existing pinning, `crates/p2p/src/tls.rs`); otherwise no stream is accepted.
- **FR-16.40** New holder limit, bot only: the operator's read-back limit (MB-2) bounds the oldest time the bot gives a requester. The bot reports it as `floor` (FR-16.27) so the client can explain the end of the list.
- **FR-16.41** The requester's own limits stay: nothing older than its automatic deletion window is asked for or stored, nothing from before "clear history", and nothing at all while the server's "Save history" switch is off (search hits are still shown; they are not stored anyway).
- **FR-16.42** `changes` follows the same rules for who may ask (sharing on, channel messages only, the requester receives the channel live, locked channels only from inside with the proof). Deletion records carry no text and are listed regardless of the holder's time limit (its 7 days, a bot's read-back limit), as long as the requester may read the channel at all; edit records whose message lies outside the time range the requester may read on that holder are listed without their body (spec 21 FR-21.31).
- **FR-16.43** Size limits, fast link (holder enforces, requester checks what it receives): frame 1 MiB; body per message 8 KiB as sent (unchanged, `core.rs:64`); `list` 500 references; `get` 500 messages and 8 MiB per answer; `blob` 512 KiB per picture (`full_image/check.rs:18`) within the existing grant budget; `search` 50 hits; `changes` 1000 records.
- **FR-16.44** Rate limits, fast link, per requester and holder: 5 requests per second with a burst of 20; searches additionally one per 2 s with a burst of 5; at most 4 open history streams per requester; an unfinished stream is closed after 30 s without progress. A request over the limit gets `deny` `rate` or `busy`.
- **FR-16.45** A Mumcord holder serves at most 3 requesters at a time over the fast link (as `MAX_SERVES` today); the bot's number is the operator's (MB-9).
- **FR-16.46** Limits, slow carrier: v2 requests draw from the same per-person budget as v1 (one per 5 s, burst 6, `core.rs:72-73`); `search` 20 hits; `list` 50 references and `get` 20 messages (search context only); `changes` 100 records per request; 64 KiB per answer.
- **FR-16.47** History traffic must not disturb voice or a running screen or camera share: history streams get a lower stream priority than media on the shared connection.

### 4.7 Changes list and stored markers (plumbing only)

- **FR-16.48** Every v2 holder keeps a **change log** per channel: records as in FR-16.31 with its own epoch and sequence numbers. Records are created by the edit/delete feature (spec 21 FR-21.27); until it writes them every list is empty. Records are kept for 90 days after the change.
- **FR-16.49** After a successful page sync with a `hist2` holder that has a certificate, also after a sync round on joining or following a channel that found no missing message, and at most once per 10 minutes per holder and channel, the client asks `changes` with its stored cursor for that holder and stores the new cursor (`e`, `next`). With `reset: true` it replaces its cursor and reads from the start. Holders without a certificate get no cursor and are not asked. The edit/delete feature additionally asks the author's own client for unconfirmed states (spec 21 FR-21.29).
- **FR-16.50** Received change records are checked for shape and limits and passed to one engine function ("apply change"), which classifies each record by spec 21: **author-verified** when the holder's certificate equals the record's `by` (FR-21.17), applied in full; otherwise **second-hand**, handled by what the receiver holds (FR-21.19). *Why:* a holder is unverified (section 4.8); applying its deletions blindly would let anyone wipe messages on other people's machines.
- **FR-16.51** Stored markers, effective immediately for sync on both paths:
  - A **deletion marker** (tombstone) holds channel, reference and deletion time, no text. An incoming synced message that matches a tombstone (FR-16.25) is dropped, on v1 and v2, and is never offered to others.
  - An **edited** message keeps the reference key of its original text. An incoming copy of the original matches it and is dropped; the edited text is what the holder serves, with `e` set.
  - Tombstones live as long as the message would have: until the automatic deletion window passes its send time, or for good when the user keeps history without limit. "Clear history" keeps working through `history_cleared` and does not create tombstones.
  - A tombstone also keeps the quote keys of the deleted message (spec 21 FR-21.40) and whether the deletion was author-verified. A message hidden on a second-hand deletion (spec 21 FR-21.19) counts as deleted for sync in both directions.

### 4.8 Trust

- **FR-16.52** Second-hand marker: a holder sets `src: 1` on a message it did not receive live itself (a Mumcord client: `synced_from` is set; the bot: its backfill origin columns, mumbot spec 06 FR-6.16). The client stores it and labels such messages as passed on (section 5.1). This answers OQ-4 of the bot's backfill spec.
- **FR-16.53** The label "from ‹name›'s history" stays the honest statement Mumcord makes: *this is what ‹name›'s program says was written.* It does not claim the message is genuine. The same holds for a bot; a bot is not more trustworthy by design, only usually more complete.
- **FR-16.54** What Mumcord guarantees on the fast link: the data comes from the program that holds the Mumble certificate the server reports for that session, and nobody in between (including the relay) can read or change it. What it cannot guarantee is listed in section 9 and repeated in the user documentation.

### 4.9 Compatibility

- **FR-16.55** Matrix:

  | Requester | Holder | Result |
  |---|---|---|
  | Older Mumcord | New Mumcord or new bot | v1 as today; the old requester still asks for 7 days only |
  | New Mumcord | Older Mumcord or older bot (no `hist2`) | v1; paging ends at the holder's 7 days / 500 messages; no search, no changes |
  | New Mumcord | New holder, fast link allowed and possible | v2 on the fast link for everything |
  | New Mumcord | New holder, no fast link | v1 for pages; v2 on plugin data for search and changes |
  | New Mumcord | New holder behind an older mumpeer (no `hist`) | relay not used for history; direct if the mode allows, else as the row above |

- **FR-16.56** Alpha rule: Mumcord, mumbot and mumpeer may change v2 incompatibly until 1.0 by agreement of the three specs. v1 and everything a standard Mumble server or the official client sees stay untouched.

## 5. UI & UX

The existing chat UI is extended; no mockup exists for this issue. Every UI change needs dark and light screenshots, committed to `docs/images/screenshots/` and embedded in the pull request. All new texts go through the normal process for every shipped locale.

### 5.1 Load earlier

The button "Load earlier messages" stays where it is (`MessageList.tsx:1050`). States:

| State | What the user sees |
|---|---|
| Idle, more may exist | The button |
| Loading, fast link | The button as a busy indicator: "Loading earlier messages from ‹name›…" |
| Loading, slow path | The same with the hint "Slow connection to ‹name›. This can take a while." and the count so far |
| Nothing older from anyone online | A quiet line instead of the button: "No earlier messages available right now." It turns back into the button when a new holder appears |
| The bot's limit reached (`floor`) and nobody else has more | "This is as far back as ‹bot name› shares history on this server." |
| The own limit reached | "Older messages are not kept on this device (history is deleted after ‹N› days)." with a link to the setting |
| Error or everyone refused | "Could not load earlier messages." with "Try again" |

Synced messages keep their label "from ‹name›'s history". A message with the second-hand marker reads "passed on by ‹name›" with a tooltip explaining that ‹name› did not see it live. Both labels use the existing label style.

### 5.2 Message search

- A search button in the chat header of a channel or private chat opens a search panel beside the message list (the existing side-panel pattern), with a text field, focus in it, Escape closes. The existing app search (Ctrl+K / Ctrl+F) is not changed and no new global shortcut is added.
- Typing at least 3 characters searches **this device** at once (debounced) and shows hits newest first: sender, date and time, excerpt with the terms highlighted.
- Below the field a status line covers the remote part, for channels only:

  | State | Status line |
  |---|---|
  | No history bot that speaks v2 is present | "Only messages on this device are searched. No history bot is on this server." |
  | Ready, not yet asked | Button "Also search ‹name›'s history" (‹name› = who would be asked, FR-16.34). Remote search starts only on this click or Enter, never while typing |
  | Asking | "Searching ‹name›'s history…" (slow path: "… over a slow connection") |
  | Done | "Showing results from this device and from ‹name›." |
  | Refused / timeout (20 s fast, 60 s slow) | "‹name› did not answer." with "Try again" |
  | Private chat | No remote part: "Private chats are searched on this device only." |

- Local and remote hits form one list, newest first, duplicates removed by message reference. A hit that exists only remotely carries the label "from ‹name›'s history".
- Selecting a hit that is stored locally scrolls the message list to it and highlights it briefly. Selecting a remote-only hit opens it inside the panel with up to 20 messages before and after (loaded on demand, FR-16.30), read-only, with "Back to results".
- "Load more results" at the end of the list while a source reports `more`.
- Empty state: "No messages found." Query too short: "Type at least 3 characters."
- Accessibility: the panel is a labelled region, results are a list reachable by keyboard (arrow keys, Enter), the status line is announced politely to screen readers, highlights do not rely on colour alone, system theme and scaling are respected.

### 5.3 Settings

- No new setting and no changed helper text: "Share my history" keeps covering at most 7 days, and other people cannot search it (QA-16.22, QA-16.24).
- The connection setting page (direct connections) lists "chat history" among the features the setting applies to.

## 6. Audio & network

- No change to audio, codecs or voice transport. History runs on the async runtime, never on the audio thread.
- Network: one more stream kind on the existing peer-to-peer connection; two plugin-data ids (`mumcord.history` unchanged, `mumcord.history2` new) through the Mumble server, paced below its plugin-message limit as today.
- Works against any unmodified standard Mumble server, with or without bot, with or without relay. Minimum server version unchanged.
- TLS is always on: the fast link is QUIC with mutual TLS pinned to the certificate hashes the server reports; through the relay the same inner connection runs unchanged (spec 04 FR-4.16).

## 7. Data & state model

One additive store migration (the next free version; a `Down` step for each change, as the existing migrations have).

| Entity | Field | Type | Rules / notes |
|---|---|---|---|
| `chat_message` (existing) | `ref_key` | BLOB(16), nullable | Reference key of FR-16.24 for channel messages and private chats; filled on insert; existing rows are filled in the background after the update, in batches (Spec 12 write rules). Index on server, conversation, `ref_key` |
| `chat_message` | `second_hand` | boolean, default false | FR-16.52 |
| `chat_message` | `edited_at` | integer ms, nullable | Set when the stored text is an edited version |
| `chat_message` | `orig_ref_key` | BLOB(16), nullable | Reference key of the original text of an edited message |
| `history_tombstone` (new) | `server_id`, `channel_key`, `ref_key`, `sent_at`, `deleted_at`, `quote_keys`, `verified` | — | Deletion markers, no text, no sender name; `quote_keys` (BLOB, up to 8 × 16 bytes) and `verified` (boolean: the deletion was author-verified) from spec 21. Removed with the server, by the automatic deletion window, and by "clear history" of the channel |
| `history_change` (new) | `server_id`, `channel_key`, `seq`, `kind`, `ref_key`, `sent_at`, `at`, `by_cert`, `body`, `rev`, `quote_keys` | — | The own change log served to others (FR-16.48); one edit record per message; records older than 90 days are dropped; the epoch is one random value per database, stored once |
| `history_sync_cursor` (new) | `server_id`, `holder_cert_hash`, `channel_key`, `epoch`, `seq`, `updated_at` | Primary key: server, holder, channel | FR-16.49. Removed with the server; rows unused for 90 days are dropped |
| `chat_message_fts` (new) | plain text per message id | SQLite FTS5, trigram tokenizer | Local search index for channels and private chats; holds the normalized text only; written and deleted together with the message (including "clear history" and automatic deletion); first build in the background in batches. Local search works on what is indexed so far and says so while the build runs |

Remote search hits and their context are memory only (FR-16.37). No message text, name, certificate hash or query appears in logs.

Sync of one page:

```mermaid
flowchart TD
    A[Join, follow or Load earlier] --> B[areq to everyone, v1]
    B --> C[avail answers, pick up to 3 holders]
    C --> D{Holder speaks hist2 and link allowed by mode and consent?}
    D -- yes --> E[Open or reuse link, wait up to 5 s]
    E -- link up --> F[v2: list, subtract known and tombstones, get, blob]
    E -- not up --> G[v1: hreq, hashes, get, part]
    D -- no --> G
    F --> H[Sanitize, de-duplicate, store with holder name]
    G --> H
    H --> I[changes request, at most every 10 min per holder and channel]
```

## 8. Technology & architecture

- **Existing crates only.** `engine`: `history_sync` gains a v2 module (messages, framing, holder and requester logic) beside the unchanged v1 state machine; both feed the same "received messages" step, so sanitizing and de-duplication exist once. `p2p`: one relay use and its wire name. `store`: the migration, the reference key, tombstone and cursor queries, the search index. `src-tauri` and UI: commands and events for search and the new load states, bindings by tauri-specta. No new dependency: SHA-256 and SQLite are already in the workspace; the task confirms with a test that the bundled SQLite (`Cargo.toml:204`) has FTS5 with the trigram tokenizer.
- **Why a reference list and then a fetch, also on the fast link:** it is the v1 idea with larger numbers, so the requester never downloads what it has, several holders can fill each other's gaps, and one piece of logic serves both paths.
- **Why search results are excerpts:** they stay small enough for the slow path and the holder never sends more of a channel than asked.
- **Why sequence numbers for changes:** "what changed since my last visit" must not depend on two clocks agreeing.
- **Why a full-text index instead of scanning:** a plain scan of a large history blocks the database for seconds; the index answers in milliseconds at the cost of some disk space (roughly the size of the message text again, times three).
- The holder side is pure logic with time and I/O passed in, like the v1 core (`core.rs:29-31`), so it runs in unit tests without a server. mumbot ports it as it ported v1.
- Platform specifics: none.

## 9. Non-functional requirements

- **Speed:** a page of 500 text messages over a direct link on a local network arrives and is shown within 2 s; over the slow path it behaves as today. Local search answers within 200 ms on 100 000 stored messages. A remote search shows its first hits within 3 s on the fast link and within 15 s on the slow path under normal load.
- **Resources:** history never blocks the audio thread and never delays voice (FR-16.47). Index building and reference backfill run in the background in small batches and pause while the app is busy.
- **Privacy:** queries and message texts are never logged. The fast link hides content from the Mumble server and from the relay. On the slow path the Mumble server forwards the data and could read it, exactly as today; this includes search queries and excerpts.
- **Honest limits of trust** (also in the user documentation):
  - A holder can invent, change, leave out or misdate messages. Nothing is signed; Mumble has no message signatures.
  - A search can be incomplete (the holder was not there, its limit, its settings) and a holder can return false hits.
  - A deleted or edited message can still exist on a holder that never learned of the change, and on any device that saw it live. Deletion can never be guaranteed.
  - The identity behind the fast link is the certificate the Mumble server reports. A dishonest server could misreport it.
  - How far back history reaches depends on who is online and what they kept.
- **Accessibility and theming:** as in section 5; keyboard operable, screen-reader labels, system theme and scaling.
- **Security:** everything received is untrusted input: sizes and shapes are checked before use, bodies and excerpts are sanitized before rendering, excerpts are rendered as text.

## 10. Build, packaging & release

- No new dependency, no packaging or signing change. Ships in 0.11.0; changelog entries under "Added" (fast history, search, paging beyond 7 days where a history bot offers it).
- Documentation: `docs/history-sync.md` gains v2 (framing, messages, limits, reference, changes) as the contract for mumbot; `docs/engine-api.md` gains the new commands and events; FR-1.60 gets a pointer to this spec.
- Test environment (`testenv/`): the local mumbot (`testenv/mumbot/`) gets an optional profile with the `history` module, and a local mumpeer with the bot's `peer` module is added for the relay criteria, each as its own container next to the server. Nothing changes on the server. Never a public server.

### 10.1 What mumbot must implement (its own spec follows in the mumbot repository)

- **MB-1** Retention may be longer than 7 days or unlimited (`retention_days`, `max_messages_per_channel`, mumbot#89); the v1 holder stops clamping to 7 days and answers within its own window.
- **MB-2** An operator setting for how far back a requester may read (the read-back limit), applied to v1 and v2 answers, to search and to changes, and reported as `floor`.
- **MB-3** Announce `hist2`; answer v2 on plugin data `mumcord.history2` (search, changes, search context) with the limits of FR-16.46.
- **MB-4** Become a peer-to-peer endpoint: announce `p2p`, answer the `mumcord.p2p` offer, accept the `mumcord-p2p` QUIC connection with its Mumble certificate, pin the requester's certificate hash as reported by the server, accept stream kind 6 only. The bot answers connections; it does not need to start them.
- **MB-5** Direct connections: only when the operator turns them on and gives the bot a reachable UDP port and public address (the operator's consent replaces the user question). Off by default.
- **MB-6** Relay: connect to mumpeer as a relay client when a token for a history connection arrives (QUIC, TLS over TCP as fallback, as spec 04 FR-4.15), so the bot is reachable without an open port. The bot must be eligible for the relay like any user (for example registered, when the relay serves registered users only).
- **MB-7** v2 holder logic: `list`, `get`, `blob` for pictures inside recorded bodies, `search` with the query rules of FR-16.32 and a full-text index, `changes` with epoch and sequence, the `src` marker from its backfill origin, every access rule of section 4.6 including locked channels and the password proof.
- **MB-8** Tombstones: a deleted message is not served and is not stored again by backfill (mumbot#91: "should not reappear through history sync or backfill").
- **MB-9** Limits of FR-16.43 … FR-16.46 with an operator-set number of simultaneous requesters; no query text, message text, name or certificate hash in logs; the bot's comment notice mentions the longer retention and that its history can be searched.

### 10.2 What mumpeer must implement

- **MP-1** A use `history` (wire `hist`) in the allow list and in the announcement, with its own limit, off or on by the operator's choice like the other uses.
- **MP-2** Accept a bot as one end of a relay session.

## 11. Acceptance criteria (verifiable in the running client)

Setup unless stated: local Mumble server from `testenv/`, Mumcord clients A, B and C with separate profiles, "Share history" on, test messages on clients sent within the last 7 days. "Bot" = the local mumbot with the history module once phase C exists. "Relay" = the local mumpeer. Never a public server.

**Paging without the 7-day limit (phase A)**
1. **AC-16.1** A holds Lobby messages that are 3 days old and others that are 10 days old (test data with back-dated times). B joins and presses "Load earlier" until the end → B has all the 3-day-old ones, in order, each exactly once, marked "from A's history", and none of the 10-day-old ones, because a client shares at most 7 days. B's requests name no 7-day start (visible in the protocol log); the mode is `off`, so everything came over plugin data. Paging beyond 7 days is verified with the bot (AC-16.15).
2. **AC-16.2** A holds 1 200 Lobby messages from the last 7 days. B joins → the newest 500 arrive; two more "Load earlier" clicks bring the rest; then the line "No earlier messages available right now." replaces the button.
3. **AC-16.3** B has "delete history after 3 days" → nothing older than 3 days is requested or stored, and the own-limit line is shown.
4. **AC-16.4** A is a Mumcord build from before this feature → B gets at most 7 days, 500 messages per page, from A, without an error.
5. **AC-16.5** B cleared Lobby's history yesterday → messages from before the clear do not come back, on either path.

**Fast link between clients (phase B)**
6. **AC-16.6** Mode `direct_only`, consent yes on A and B, 1 200 messages with 20 inline pictures on A. B joins and loads everything → the connection info shows a direct link, the transfer of each page finishes within 2 s, every picture is shown, and a packet capture on the server shows no `mumcord.history` `part` packets and no `mumcord.image` packets for it.
7. **AC-16.7** Mode `relay_first` (default) with the relay allowing `hist` → the same result over the relay; neither client learns the other's IP address (connection info shows "relayed").
8. **AC-16.8** Mode `relay_only` without a relay, and mode `off` → history arrives over plugin data as in AC-16.1.
9. **AC-16.9** Mode `direct_relay`, consent undecided on B: joining a channel never shows the consent question and syncs over the slow path (or relay, if present); pressing "Load earlier" shows the question; answering "No" keeps the slow path and the question does not return.
10. **AC-16.10** B's direct path is blocked (firewall rule on the test machine) and no relay exists → the page starts on the slow path after at most 5 s and completes.
11. **AC-16.11** A leaves the server in the middle of a page → B keeps what arrived and fetches the rest from C; no message appears twice.
12. **AC-16.12** Locked channel: B only listens to it → no history, no search hits and no changes from A on either carrier. B inside it with the right password → history arrives; with a wrong password where A holds a token → `deny`.
13. **AC-16.13** While A shares its screen to B, B loads 1 200 messages from A → the share shows no visible stutter and voice stays clean.

**Bot as a holder (phase C)**
14. **AC-16.14** Only the bot holds Lobby history (30 days of test data, unlimited retention, read-back limit off). B joins with relay available → B pages back through all 30 days over the relay. With the bot's direct port enabled and mode `direct_only` → the same over a direct link.
15. **AC-16.15** The bot's read-back limit is 14 days → B's paging ends at 14 days with the line "This is as far back as ‹bot› shares history on this server."; a search for a word that occurs only in older messages finds nothing from the bot.
16. **AC-16.16** A message the bot obtained by backfill is shown on B as "passed on by ‹bot›".
17. **AC-16.17** A bot from before this feature → B syncs from it with v1 as today.

**Search (phase D)**
18. **AC-16.18** B searches a word that exists in its local Lobby history → hits appear while typing, the terms are highlighted, selecting one scrolls the chat to that message. The same works in a private chat, and no remote request is made there.
19. **AC-16.19** A word that exists only in the bot's 20-day-old messages → after "Also search ‹bot›'s history" the hit appears with its label; selecting it shows it with neighbours in the panel; B's local history is unchanged afterwards. Repeated with mode `off` → the same result over plugin data with the slow-connection hint.
20. **AC-16.20** Search rules: a 2-character query shows the hint and sends nothing; a word in a channel B may not read returns no hit and no excerpt; the logs of B and of the holder contain neither the query nor any message text.

**Changes list and markers (phase E)**
21. **AC-16.21** A deletion record for one of A's messages reaches B author-verified (A deletes the message with the edit/delete feature while B is offline, or, until that feature writes change logs, a test hook in debug builds adds the record to A's change log): after B's next sync with A the message is gone on B, a later sync from C (who still has it) does not bring it back, and B does not offer it to others.
22. **AC-16.22** B's cursor: a second `changes` request to the same holder returns only records added since the first; after the bot's change log is recreated (new epoch) B receives `reset` and reads the list from the start without duplicates.
23. **AC-16.23** Replaced by spec 21 AC-21.19: a second-hand change record (from a holder that is not the author) never replaces what B received first-hand.

**General**
24. **AC-16.24** An official Mumble client in the same channel sees no stray text or errors during any of the above, and the server log shows no rejected messages.
25. **AC-16.25** Dark and light screenshots of the load states, the search panel (local hits, asking, remote hits, context view, empty state) and the two message labels are committed to `docs/images/screenshots/` and embedded in the pull request.

## 12. Decision log

| No. | Decision | Why (short) |
|---|---|---|
| QA-16.1 | One sync for every holder; the bot is one more holder | Product owner. Works without bot and without relay |
| QA-16.2 | Fast link chosen by `p2p_mode`, its per-server override and the consent, exactly like images; slow path as fallback | Product owner. One privacy setting for all features |
| QA-16.3 | Pictures in old messages use the same link and rules | Product owner |
| QA-16.4 | No 7-day limit on the requester; the bot operator decides how far back people may read from the bot | Product owner |
| QA-16.5 | Search runs on the holder, returns hits only, works on the slow path | Product owner |
| QA-16.6 | The changes list is part of v2 from the start; the edit/delete feature is a separate spec | Product owner |
| QA-16.7 | Nothing on the Mumble server; breaking changes between Mumcord, mumbot and mumpeer are allowed in alpha | Product owner |
| QA-16.8 | v1 stays untouched; v2 is a new message set announced by `hist2`, on stream kind 6 and on data id `mumcord.history2` | The existing rule for breaking changes; old programs never see a packet they cannot read |
| QA-16.9 | Discovery stays the v1 `areq`/`avail`; the link is negotiated by the existing peer-to-peer signalling, not advertised in `avail` | One place decides the link |
| QA-16.10 | Own relay use `hist` | Relay operators can allow and limit history separately; an older relay simply is not used |
| QA-16.11 | Background sync never shows the consent question; user actions may | Same as synced images today |
| QA-16.12 | Wait at most 5 s for a link, then slow path; no switching mid-request | History must not feel stuck; simple to reason about |
| QA-16.13 | Pages on the slow path use v1; only search, its context and changes use v2 there | v1 is already tuned for the slow line |
| QA-16.14 | Reference list, then fetch, also on the fast link; 500 per page everywhere | Same logic on both paths, exactly-once across holders |
| QA-16.15 | Message reference = 16-byte hash of channel, author and text, plus time with 5 s tolerance; nearest copy wins on collision | Stable without ids; colliding messages are indistinguishable anyway |
| QA-16.16 | Changes list by epoch and sequence number per holder | Independent of clocks |
| QA-16.17 | Change records from holders are not applied until the edit/delete spec defines whom to trust; tombstones already block re-sync | Unverified holders must not be able to hide messages |
| QA-16.18 | Substring search, at least 3 characters, all terms must match; SQLite FTS5 trigram locally and on the bot | Works for every language; same result on every holder |
| QA-16.19 | Remote search starts on an explicit click; bots are asked first | The query is sent to someone else's program |
| QA-16.20 | Remote hits are not stored locally | Avoids gaps in the stored history |
| QA-16.21 | Second-hand marker `src` on messages a holder did not see live | Honest labelling; closes the bot spec's open question |
| QA-16.22 | Mumcord clients keep sharing at most 7 days (and never more than their own automatic deletion keeps). Only the requester loses the 7-day start; history older than 7 days comes from a history bot. No new setting, helper text unchanged | Product owner (was OQ-16.1). A default-on switch must not silently start sharing more |
| QA-16.23 | The bot's read-back limit is one number for everyone, set by the bot's operator | Product owner (was OQ-16.2). Simple and predictable; details in the mumbot spec |
| QA-16.24 | A search query is never sent to other people's clients; remote search asks history bots only | Product owner (was OQ-16.3). The query is personal data |
| QA-16.25 | v2 messages are Bovnar documents on the fast link (direct and relay) and, reassembled, on the slow path; only the slice envelope of the slow path keeps the v1 layout | Product owner. One self-describing format across the project, validated the same way everywhere |

## 13. Open points & risks

**Open questions for the product owner**

OQ-16.1 to OQ-16.3 are decided: see QA-16.22 to QA-16.24.

- **OQ-16.4 Who may author changes and how are they trusted?** Needed before FR-16.50 applies anything. Options for the edit/delete spec: only the author's own client, verified by a signature with the Mumble certificate (strong, needs a signature field; the record format leaves room for it), or trust in the bot as the server's record keeper (simple, weaker). Not decided here.
- **OQ-16.5 Jumping from a remote search hit into the main chat** (loading the history around it into the local store) is left out because it creates gaps. Is the read-only context view in the panel enough for the first version?
- **OQ-16.6 Shared files in old messages.** This spec assumes file cards sync as text and the file itself is not available from history holders. Confirm, or name it as a later feature.
- **OQ-16.7 Tester bot and test hook.** AC-16.21 needs a debug-only way to create a trusted change before the edit/delete feature exists. Acceptable, or should phase E wait and ship together with that feature?

**Risks**

- **mumbot as a QUIC endpoint is the largest single piece** (MB-4 … MB-6) and lives in another repository. Phases A, B and D (client to client) do not depend on it.
- **Hello feature slots:** `hist2` uses the 15th of 16 slots (`mumcord.rs:57`). The next feature needs the limit raised or features merged.
- **Index size and first build** on large existing histories; mitigated by background batches and by local search working on the partial index.
- **Clock differences** between holders above 5 s produce duplicates today and will also make references miss. Unchanged behaviour, now also relevant for tombstones.
- **History beyond 7 days needs a bot** (QA-16.22): between clients alone paging ends at 7 days; the end-of-list line must not promise more.
- **Relay load:** history is bursty; the relay's own limit for `hist` (MP-1) is the control.

## 14. Impact on the roadmap

- `specs/roadmap.md` lists this spec for 0.11.0.
- `specs/01-foundation-specification.md` FR-1.60 and `docs/history-sync.md` get pointers; their 7-day statements are narrowed to the answering client when phase A lands.
- mumbot: a new spec for MB-1 … MB-9 (mumbot#89), and the edit/delete spec (mumbot#91) builds on FR-16.31 and FR-16.48 … FR-16.51. mumpeer: a small spec or issue for MP-1 and MP-2.
- Mobile: the engine parts arrive with the shared engine; UI later.

## 15. Implementation split

One fresh agent per task. Each phase is verifiable on its own against the local test server.

| Phase | Mumcord | mumbot / mumpeer | Verified by |
|---|---|---|---|
| **A** No 7-day limit on the requester, paging on v1 | Remove the limit on the requester only, client holders keep 7 days (FR-16.14 … 16.20), load states of section 5.1 | MB-1 (retention, no clamp) | AC-16.1 … 16.5 |
| **B** Fast link client to client | `hist2`, stream kind 6, relay use `hist`, v2 `list`/`get`/`blob`, link choice, limits, reference key and migration (FR-16.1 … 16.13, 16.21 … 16.29, 16.38 … 16.47) | MP-1 | AC-16.6 … 16.13, 16.24 |
| **C** Bot as an endpoint | Test environment profile; `floor` line; second-hand label (FR-16.40, 16.52) | MB-2, MB-4 … MB-7 (without search), MP-2 | AC-16.14 … 16.17 |
| **D** Search | Local index, search panel, v2 `search` on both carriers (FR-16.30, 16.32 … 16.37, section 5.2) | MB-3, MB-7 (search) | AC-16.18 … 16.20, 16.25 |
| **E** Changes plumbing | Change log, cursor, tombstones, `changes` on both carriers (FR-16.31, 16.48 … 16.51) | MB-7 (changes), MB-8 | AC-16.21 … 16.23 |

Order: A first (small, immediate benefit, no new protocol). B before C and D. E can run in parallel with D after B. Documentation and changelog with each phase.
