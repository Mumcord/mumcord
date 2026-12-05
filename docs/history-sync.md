# History sync: locked channels and the password proof

Mumcord clients fill each other's chat history through plugin data with the data id
`mumcord.history` (FR-1.60). The packet format and the normal flow (`areq`, `avail`, `hreq`,
`hashes`, `get`, `part`, `deny`) are described in `crates/engine/src/history_sync/wire.rs` and
in [engine-api.md](engine-api.md) under "History sync". This page covers the rules for locked
channels (issue #382) and is the contract for every program that answers history requests,
Mumcord and mumbot alike.

## Why

On a standard Mumble server, _Listen_ is a separate permission from _Enter_ and everyone has it
by default. A channel locked with a password (access token) or an ACL that denies _Enter_
still lets anyone listen to it. History sync used to answer everyone who received a channel
live, listeners included, so anyone could collect a week of a locked channel's chat.

## Locked channels

A channel is **locked** when it or any of its parent channels has `is_enter_restricted` set
(`ChannelState`, Mumble 1.4+). The server sets the flag only from a channel's own ACL, so an
inherited lock is found through the parent. A locked root locks every channel. A channel the
client does not know counts as locked.

Rules for a locked channel:

- **Answerers** answer only requesters who are **physically in the channel** right now
  (`UserState.channel_id`; the server checks _Enter_ for every self-move). Listening is not
  enough. This is checked for `areq`, for `hreq` and again before sending messages for `get`.
  An open answer ends as soon as the requester leaves the channel. Everything else stays as it
  is: messages only from before the requester started receiving the channel live, at most
  500 messages per answer and, for a Mumcord client, at most 7 days back (see "How far back"
  below), the per-person request budget and the limit of open answers.
- **Answerers holding access tokens** also ask for the password proof (below) before they send
  the hash list. A client cannot tell a password channel from one locked by groups, so an
  answerer with at least one token asks for the proof for every locked channel.
- **Answerers without any token** (they got in through groups, registration or an admin)
  answer locked channels on physical presence alone.
- **Requesters** ask for a locked channel's history only while they are inside it. Following
  a locked channel brings no history; "Follow all" skips channels the user may not enter.

Open channels behave as before: whoever is in a channel or listens to it is answered.

## The password proof

### Packets

Both use the normal packet layout: a JSON header, `\n`, then a binary body. Version stays
`v: 1`; programs that do not know the kinds ignore them as malformed.

| `t`     | Header fields                                   | Body                                                  | Direction            |
| ------- | ----------------------------------------------- | ----------------------------------------------------- | -------------------- |
| `chal`  | `r` (the `hreq`'s request id), `c` (channel id) | exactly 16 bytes: the nonce                           | answerer → requester |
| `proof` | `r` (the same request id)                       | 0 to 16 proofs of exactly 32 bytes each, concatenated | requester → answerer |

Example: `{"v":1,"t":"chal","r":7,"c":12}\n<16 random bytes>`.

### Computing a proof

```
K     = HMAC-SHA256(key = "mumcord.history.token.v1" (ASCII), message = token (UTF-8))
proof = HMAC-SHA256(key = K, message =
          nonce (16 bytes)
        ‖ channel id (u32, big endian)
        ‖ len(requester cert hash) (u8) ‖ requester cert hash (ASCII)
        ‖ len(answerer cert hash) (u8)  ‖ answerer cert hash (ASCII))
```

- The certificate hashes are the ones the server reports in `UserState.hash` (40 lowercase hex
  characters for SHA-1).
- The requester sends one proof per access token it holds, at most 16, in any order.
- The token itself, or a plain hash of it, is never sent.

### Answerer

On `hreq` for a locked channel, while holding at least one access token:

1. Check the requester as for any locked channel (sharing on, physically inside, budget,
   fewer than 3 open answers and challenges). Otherwise `deny`.
2. Requester or own certificate hash missing: `deny`.
3. Make a fresh nonce of 16 random bytes from a cryptographic random source. Remember it
   together with the requester's session, the request id `r`, the channel, the requested range
   and the time.
4. Send a `PermissionQuery` for that channel for yourself, then send `chal`.

On `proof` from the requester for `r`:

1. Find the challenge of exactly this requester session and request id. None: ignore the
   packet. A challenge is removed by the first `proof` that names it, valid or not, so a nonce
   is never accepted twice.
2. The challenge is older than 10 s: `deny`. Challenges nobody answers get a `deny` after
   10 s too.
3. The server's answer to the own `PermissionQuery` for that channel must have arrived after
   the challenge was made, with _Enter_ (`0x04`) set. Otherwise (for example the password
   was changed on the server and the own token is outdated): `deny`.
4. The requester must still be inside the channel: otherwise `deny`.
5. Recompute the proof for every own token and compare each received proof in constant time.
   No match: `deny`.
6. Match: send the `hashes` as for an open channel and keep the answer for `get`. Before
   sending messages for that `get`, check again that the requester is inside and that the last
   known own _Enter_ permission there is still set; otherwise `deny`.

### Requester

On `chal` for an own open `hreq` `r` to that answerer, for the same channel, while still
waiting for its hash list:

- Send `proof` only if the answerer is **physically in that channel** (so nobody outside it can
  collect proofs to guess a password offline), the own certificate hash is known and the
  client holds at least one access token.
- Otherwise give up on that answerer at once and continue with the others.

### Deny and silence at a glance

| Situation                                                      | Answer  |
| -------------------------------------------------------------- | ------- |
| `areq` for a locked channel from someone not inside it         | silence |
| `hreq` for a locked channel from someone not inside it         | `deny`  |
| No certificate hash on either side (proof needed)              | `deny`  |
| Proof too late (> 10 s), wrong, or own _Enter_ not confirmed   | `deny`  |
| Unanswered challenge after 10 s                                | `deny`  |
| `proof` without a matching challenge (replay, other requester) | silence |
| `get` after the requester left or the own _Enter_ was lost     | `deny`  |

## Images as hash references (0.7.0, issue #402)

A `part` carries stored bodies as sanitized HTML, so inline pictures used to travel as base64 inside the JSON, once per message and per sync. From 0.7.0, clients announce the hello feature `histimg`. For a requester that announced it, the answering client replaces the `src="data:image/…;base64,…"` attribute of each inline picture with `data-mumcord-image="<sha256 hex>:<size>:<type>:<width>x<height>"` and sends the content hash of its stored body in the message's `k` field (the requester cannot compute it without the image bytes). Nothing else in the body changes, so putting the `src` back gives the holder's body byte for byte. The body limit of 8 KiB applies to the body as sent; the pictures follow the full-image limits.

- **Requester:** stores and shows the body with placeholders of the right size, then fetches each missing picture from the holder through the full-image path (direct stream kind 1, else `mumcord.image` plugin data), one at a time and spaced to the holder's request limit. Bytes must match hash, size, type and pixel size; pictures already in the local image cache are not fetched. The arrived picture is written back into every stored message of the channel that waits for it, and the message is sent to the UI again (`historySynced`, same id). A message still waiting for a picture counts as known only by its text key, so the next sync fetches it again and retries the picture without storing a second copy. With "Load full-size images from others" off, the placeholder offers a manual load.
- **Holder:** answers with references only while "Offer my full-size images" is on and only to requesters that announced `histimg`; everybody else gets the full bodies exactly as before. A picture is served by hash only to a requester that was sent a message containing it (a grant per requester and picture, valid for an hour after last use) and only while it may still read that message: a locked channel only while the requester is inside, with the own Enter permission confirmed where the password proof was used. Pictures of private chats are never granted. Any other request is answered like an unknown hash.

## How far back (0.11.0, spec 16 phase A)

- **Requesters** no longer ask for the last 7 days only. `from` in `areq` and `hreq` is `0`
  unless the user cleared the channel (the time of the clear plus 5 s) or has "Delete chat
  history older than N days" on (the start of that window). Nothing older than that start is
  asked for or stored.
- **A Mumcord client that answers** still shares at most its last **7 days**: it raises `from`
  to `now − 7 days` for every request, exactly as before. People's own computers do not hand
  out their whole stored history. Its automatic deletion may keep even less.
- **A history bot** may answer further back: as far as its operator allows. That is the only
  way to read history older than 7 days. A holder that keeps a 7-day limit simply has nothing
  older to offer; a requester never treats that as an error.
- **Pages.** An answer holds the holder's newest 500 messages of the asked range (`avail`
  reports how many it has in the whole range). The requester remembers per channel where the
  page of a holder that has more ended and asks for `[from, end of that page]` on the next
  "Load earlier messages", so pages follow each other without gaps, whatever is already
  stored locally. The millisecond a page ended at is asked for again and removed as a
  duplicate. A page that brought nothing new (everything was stored already) is followed by
  the next one without another click. Pages the user asks for are spaced to the holders'
  request budget (two requests per page and holder, one request per 5 s, burst 6), because a
  holder out of budget stays silent and would look like the end of the history.
- **The end of the list** is reported with `historySyncStatus.end`: `more` (another page can
  be asked for), `exhausted` (nobody connected offers anything older; offered again as soon
  as someone new connects), `ownLimit` (the own deletion window starts here, with
  `limitDays`) or `failed` (every holder refused or dropped out, or the page stayed
  incomplete; asking again repeats the page). While a page loads, the event names the holder
  asked first and counts the messages added so far.

## The fast link: protocol v2 between clients (0.11.0, spec 16 phase B)

Two Mumcord clients that both announce the hello feature `hist2` (and `p2p`) load history over
their peer-to-peer connection instead of plugin data. Discovery does not change: the requester
still sends the v1 `areq` to everyone and holders answer `avail`. Protocol v1 is untouched on
the wire, and `hist2` is only announced by a client that also answers v1.

### Which link

- A history stream is a bidirectional stream of **kind 6** on the shared peer-to-peer
  connection of the two people, with the relay use **`hist`** (mumpeer: `history`). The
  connection setting (`p2p_mode`), its per-server override and the consent for direct
  connections decide direct, relay or nothing, by the same code as for images and files:

  | Mode                    | Relay announces `hist`             | No relay, or it does not list `hist`        |
  | ----------------------- | ---------------------------------- | ------------------------------------------- |
  | `direct_relay`          | direct, then relay, then slow path | direct, then slow path                      |
  | `relay_first` (default) | relay, then slow path              | as the other features there, then slow path |
  | `direct_only`           | direct, then slow path             | direct, then slow path                      |
  | `relay_only`            | relay, then slow path              | slow path                                   |
  | `off`                   | slow path                          | slow path                                   |

  A relay announcement without a use list (`u`) comes from a relay older than this and is not
  used for history.

- The sync on joining or following a channel and the pictures of synced messages never show
  the direct-connection question; "Load earlier messages" may. While the consent is undecided
  or "no", only the relay is used.
- An open connection is used at once. Otherwise the link is started and the request waits at
  most **5 s**; then this holder is asked with v1 (`hreq`, `get`) like any other. The
  connection attempt goes on in the background for later requests. A request never changes
  its carrier while it runs. A stream that breaks is tried once more on a new stream while the
  connection is open; what arrived is kept, and after the second failure the holder is asked
  with v1 for the rest.
- Order for one page: at most 3 holders by the size of their offer, those that speak `hist2`
  first, one after another; what one delivered is not asked from the next. Holders that only
  speak v1 are asked afterwards, together, for what is still missing.
- History streams have a lower QUIC stream priority (−1) than screen, camera and voice data.
- `historySyncStatus.fast` tells the UI whether the named holder is asked over the fast link;
  the hint "Slow connection to …" is only shown on the slow path.

### Framing

The requester opens the stream, writes the kind byte `6` and one request. The holder answers
on the same stream and closes it. A frame is a 4-byte big-endian length and one **Bovnar
document** of at most 1 MiB; the length is checked before anything is read. An answer is one
or more frames, the last with `last` = true. Every document has `v` (layout version, `1`) and
`t` (type). Unknown entries are ignored, a missing optional entry is absent, a document with
a higher `v` is refused, and every field is checked for type, length and range after decoding.
Binary fields are byte values.

A message reference `m` is a set `{k, ts}`: `k` is the first 16 bytes of SHA-256 over
`mumcord-history-ref-v2`, the channel key (its path), the sender (`cert:<hash>`, or
`name:<name>` without a certificate) and the normalized body with pictures in their reference
form (the body input of the v1 text key), each part followed by a zero byte. `ts` is the send
time in Unix ms as the holder stored it. Two references mean the same message when `k` is
equal and the times differ by at most 5 s; of several stored copies the nearest in time is
meant, the older one on a tie.

| Request `t`                         | Entries                                                                                                                                         | Answer                                                                                          |
| ----------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `list`                              | `c` channel id, `before` ms (exclusive), `after` ms (inclusive, optional), `limit` (1 to 500, default 500), `dir` `"back"` (default) or `"fwd"` | `refs`: `n`, `more`, `floor` (optional), `m` = list of `n` references, oldest first             |
| `get`                               | `c`, `m` = list of at most 500 references                                                                                                       | `msgs`: `m` = list of `{ts, n, h?, b, k?, src, e?}`                                             |
| `blob`                              | `c`, `h` sha256 as hex text, `n` size in bytes                                                                                                  | `blob`: `d` = the bytes (at most 512 KiB)                                                       |
| `proof` (after `chal`, same stream) | `macs` = list of at most 16 values of 32 bytes                                                                                                  | the answer to the `list`                                                                        |
| any                                 |                                                                                                                                                 | `deny`: `why` = `not-allowed`, `locked`, `rate`, `busy`, `too-large`, `use-v1` or `unsupported` |
| `list` on a locked channel          |                                                                                                                                                 | `chal`: `nonce` (16 bytes), not the last frame; the requester sends `proof`                     |

- `refs.more` says that the holder has more messages in the asked range beyond the listed ones
  (older for `back`, newer for `fwd`). `floor` is the oldest send time the holder gives this
  requester: a Mumcord client reports `now − 7 days`. The next page asks with `before` = the
  oldest listed time + 1 ms. When a history bot's `floor` lies inside the range and nobody else
  has more, "Load earlier messages" ends with "This is as far back as ‹bot› shares history on
  this server." A person's client reports its floor too, but its 7 days are never named that way,
  so the line does not promise more than a bot can give.
- `msgs`: `ts`, `n`, `h`, `b`, `k` as in v1 (`k` is the v1 content hash of the holder's inline
  body, sent with a body whose pictures became references). `src` is `1` when the holder got
  the message from someone else's history, else `0`. The requester stores it with the message
  (`chat_message.second_hand`) and labels such a message "passed on by ‹holder›" instead of
  "from ‹holder›'s history", with a tooltip saying the holder did not see it live. `e` (`{at, k}`) marks an edited message;
  nothing sets it yet. A long answer is split into frames of at most 1 MiB, 8 MiB in all.
- `search` and `changes`, and every unknown `t`, are answered with `deny` `unsupported` by a
  Mumcord client.
- The plugin-data carrier of v2 (`mumcord.history2`) is not used for loading pages and is not
  built yet; pages on the slow path stay on v1.

### Rules on the fast link

Every request is checked on its own, with exactly the rules of v1, so the fast link never
gives more than plugin data does:

- "Share my history" is on; channel messages only; the requester receives the channel live
  and gets only messages from before it started to; at most the last 7 days; a locked channel
  only for a requester inside it.
- The holder keeps no answer between `list` and `get`: `get` applies all rules again and
  serves only references that match a stored message the requester may read at that moment.
  References to anything else are silently left out.
- A holder with access tokens answers `list` on a locked channel with `chal` and continues
  after a valid `proof` (same computation, 10 s single-use nonce and own `PermissionQuery` as
  above). Because `get` and `blob` arrive on their own streams, the holder remembers the
  proof per requester and channel for 60 s; without a fresh proof they are refused with
  `locked`. The proof ends when the requester leaves the channel.
- `blob` follows the grant rule of the picture references above: only a picture of a message
  this requester was sent, for one hour after last use, in the channel it was sent for, and
  while that message may still be read. Pictures are fetched one after another without the
  spacing of the full-image path; a picture that cannot be had this way is fetched through
  the full-image path as before.
- Limits per requester: 5 requests per second with a burst of 20, at most 4 open history
  streams, at most 3 requesters served at a time (`deny` `rate` or `busy`), and a stream
  without progress for 30 s is closed. The connection's client certificate is the one the
  server reports for that session (the pinning of every peer-to-peer connection).
- The requester checks what it receives: at most 500 references, only references inside the
  asked range, only messages it asked for, bodies of at most 8 KiB, then the same sanitizing
  and de-duplication as on the slow path. A reference that was listed but not delivered counts
  as dealt with, so paging goes on.

### Stored reference key

`chat_message.ref_key` holds `k` for channel messages. It is written with every new message;
rows from before 0.11.0 are filled in the background in small batches, and on demand for the
range a `get` asks about.

Once every row has its key, the app removes the duplicates that syncs before 0.11.1 stored, one
time only (migration v41 marks it pending in `history_duplicate_cleanup`), in one transaction
(`Store::remove_synced_duplicates_once`). Copies of a channel message share the reference key.
They are paired one to one: going from the best copy (received live, else one its holder
received live, else the oldest stored), each kept copy takes at most one copy from each other
source, the nearest in time within `SKEW_MS`. A source is "received live here" or one holder's
first-hand or passed-on copies; two copies from the same source never pair, because that source
had the message twice. So a message sent twice keeps two copies even when one holder had both.

A holder whose clock ran wrong had its copies stored tens of seconds off. Its offset is used
only when it shows alike (within 1 s of the median) on at least five messages that have exactly
one live copy and one first-hand copy from that holder, on four in five of all such messages,
and is at most 30 seconds; its first-hand copies are then compared at the corrected time, still
within `SKEW_MS`. A holder with a right clock leaves no such copies (the sync did not store
them), only real repeats at scattered distances, so it never gets an offset.

Copies received live are never removed, nor copies with an edit, a deletion or a change report
of their own. Dismissed link previews and the download state of a removed copy move to the copy
it paired with; nothing else refers to a message row.

## Message search (0.11.0, spec 16 phase D)

The search panel of a chat searches this device at once and, for a channel, history bots on
request. A query is personal data: it goes only to history bots, never to another person's
client, and neither the requester nor the holder logs it.

### Query rules

Identical for the local index and for every holder: the query is split at whitespace into at
most 8 terms of at least 3 characters each and is at most 128 bytes. A message matches when its
plain text (tags removed, entities decoded, whitespace collapsed, case folded) contains every
term as a substring. No operators, no wildcards. Mumcord leaves out words shorter than 3
characters before it searches or sends anything ("I am here" searches "here"); with none left
nothing is searched.

### Local index

`chat_message_fts` (store migration v36) is an SQLite FTS5 table with the trigram tokenizer: one
row per message (rowid = message id) with its plain text, for channels and private chats.
Triggers remove the row when the message goes (clear history, automatic deletion, server
removal) or its body changes; the engine writes the new text, so an edit is re-indexed and a
deleted message (empty body) is not. Messages from before the update are indexed in the
background in small batches; until that is done the panel says that older messages may be
missing.

### Asking a history bot

Holders: sessions whose hello carries the `bot` object with the module `history` and the
feature `hist2`, at most 2, and only for a channel the requester may read from others (it
receives the channel live; a locked one only from inside, with the password proof). The search
starts only on the user's click or Enter.

- Request `search` `{c, q, before?, limit}`; answer `hits` `{n, more, m: [{m: {k, ts}, n, h, s}]}`,
  newest first. `s` is a plain-text excerpt of at most 300 bytes around the first match; `h` is
  `null` when absent (every record has the same entries). Limits: 50 hits on the fast link, 20
  on plugin data.
- The fast link is used when it is open or comes up within 5 s (the user started the search, so
  the direct-connection question may be shown); then the answer must arrive within 20 s.
  Otherwise the request goes over plugin data `mumcord.history2` and may take 60 s.
- Selecting a remote-only hit loads its context from the same bot: `list` `dir: "back"` with
  `before` = hit time + 1 and `limit` 21, `list` `dir: "fwd"` from hit time + 1 with `limit`
  20, then `get` for the references (20 per request on plugin data). The messages are
  sanitized and shown read-only in the panel.
- Remote hits and their context are kept in memory only and never stored, so "Load earlier"
  never meets a block of old messages with a gap before it.

A Mumcord client never searches for others: it answers `search` with `deny` `unsupported` on
both carriers.

### The slow carrier `mumcord.history2`

v2 documents over plugin data, sent only to sessions that announced `hist2`. Each document is
cut into slices; every plugin-data packet is the JSON line
`{"v":2,"r":<request id>,"i":<slice index>,"last":<bool>}`, a line feed and the slice (the
envelope of `mumcord.msgedit`, with version 2). The answer carries the request id of its
request; a `chal` is answered with `proof` under the same id. A reassembled document is at most
64 KiB and is decoded only then. Packets share the pace of v1 (3 per second, round robin per
receiver), and every v2 request draws from the same per-person budget as v1 (one per 5 s, burst
6). Only `search`, `changes` and `list`/`get` for a search context travel here, with the limits
`search` 20, `list` 50, `get` 20, `changes` 100; a Mumcord client answers `list`, `get` and
`blob` here with `deny` `use-v1`, because it never returns search hits and pages stay on v1.

## Changes list (0.11.0, spec 16 phase E)

Every v2 holder keeps a change log: what was edited or deleted, so a device that was away
learns about it on its next sync. Since spec 21 phase B the log is written by the edit/delete
feature (FR-21.27): every author-verified change of a channel message enters it, that is the
own changes, those witnessed as live notices from their author (also of messages not held), and
those read from the author's own changes list. Second-hand records, guests' changes and private
chats never enter it (FR-21.21, FR-21.22), so hearsay is at most one step from the author.

- Request `changes` `{c, since?: {e, q}, limit}`; answer `changes`
  `{e, next, more, reset, m: [records]}`, oldest record first. A record is
  `{q, t: "edit" | "del", m: {k, ts}, at, by, rev, qk: [16-byte keys], b}`: `m` names the
  message as originally sent, `by` is always the author's certificate hash, `rev` the revision,
  `qk` up to 8 quote keys, `b` the newest body of an edit (`null` for a deletion, and for an
  edit of a message older than the requester may read). Limits: 1000 records on the fast link,
  100 on `mumcord.history2`, and the answer stays within one frame or 64 KiB (`more` then says
  the rest follows).
- `e` is the holder's epoch, one random number per database (`history_change_epoch`); `q` rises
  by one per record and is never reused. `since` with an unknown epoch gets the log from the
  start with `reset: true`; without `since` the log starts at its beginning.
- Access is that of `list`: sharing on, the requester receives the channel live, locked channels
  only from inside. Deletion records carry no text and are listed whatever the holder's 7-day
  limit; edit records outside it go without `b`. A Mumcord holder serves `changes` for a locked
  channel it holds passwords for only while the requester's password proof of a `list` moments
  before is fresh; otherwise it answers `deny` `locked`.
- The log keeps one record per message and drops records after 90 days: an edit replaces an
  older edit record (higher `rev` wins, on a tie the later `at`), and a deletion replaces the
  edit record, so the log never serves the text of a deleted message; a deletion is logged
  once and no edit after it.

### Requester

After a sync round of a channel (also one that found nothing missing), every holder of the
round that has a certificate and announced `hist2` is asked once, at most every 10 minutes per
holder and channel, in the background (the direct-connection question is never shown). The
cursor (`history_sync_cursor`: server, holder certificate, channel → epoch, next) is stored
after each answer.

Each record goes through one function. A record whose `by` is the holder's own certificate is
**author-verified** (spec 21 FR-21.17) and carried out like a live change notice of the author,
with all rules of spec 21; an author-verified deletion also leaves a deletion marker, whether or
not the message is here. The rules are measured at the record's `at`: an edit made within 24
hours of sending counts however late it arrives.

Every other record is **second-hand** (FR-21.19) and handled by what the requester holds of the
message (found by `m` and `by`, nearest within 5 s):

| Held …                      | Second-hand deletion                                                                           | Second-hand edit                                                        |
| --------------------------- | ---------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| received live               | **Hidden**: shown as deleted, out of search and sync, the text stays stored (`change_state` 1) | **Marked**: the original text stays, with "(edited)" (`change_state` 2) |
| only from someone's history | Erased, placeholder                                                                            | Replaced by `b`, labelled as that holder's history                      |
| not at all                  | Deletion marker (not verified)                                                                 | Nothing                                                                 |

Edits past the 24-hour limit, of a deleted message or with a `rev` not above the applied one
are ignored. A hidden or marked message keeps the holder's display name (`change_reporter`).
Its author is then asked for its own changes list as soon as it is present with `hist2` (on its
hello, and after the round that reported the change; FR-21.29): an author-verified deletion
erases the hidden message, an author-verified edit replaces the text and ends the mark or the
hiding. The user can bring a hidden message back with "Show message" (FR-21.20), which also
drops its unverified deletion marker.

### Edited copies

A holder sends an edited message in `get` answers with `e: {at, k, rev}`, `k` being the
reference of the original text (FR-16.28). A requester that holds that original, or any version
of it, does not store the copy again: the copy goes through the same function as a change
record from that holder (author-verified when the holder is the author). A requester that holds
nothing of it stores the edited copy with the original reference, so later changes still find
it. A copy of an original whose edit is in the requester's own change log is stored in its
edited form (FR-21.30). A message that was edited or deleted here is never stored again from a
copy of its original.

### Deletion markers

`history_tombstone` holds channel, reference, send and deletion time, quote keys and whether
the deletion was author-verified; no text, no name. A synced message that matches a marker
(same key, within 5 s) is dropped on both protocols and counts as dealt with, so paging moves
on; remote search hits that match one are not shown. Markers go with the automatic deletion
window, with "clear history" of their channel or server, and with the server.

Since spec 27 the log also holds **reaction records** (`t: "react"`), see "Reactions in the
changes list" below. They share the sequence `q` with edits and deletions, so one cursor covers
all kinds.

## Change notices: edited and deleted messages (spec 21, phase A)

A client that edits or deletes an own message tells the other Mumcord clients with a
**change notice**. Code: `crates/engine/src/msgedit/` (`wire.rs` the format, `send.rs` whom it
goes to, `receive.rs` the checks). This section is the contract for other implementations
(mumbot, MB-21.1 and MB-21.2).

### Transport

- Mumble plugin data with the data id `mumcord.msgedit`.
- Sent **only** to sessions whose hello announced the feature `msgedit`, never broadcast and
  never as a chat text. Receivers of a channel notice: the sessions that are in that channel
  or listen to it. Receivers of a private notice: every session with the partner's
  certificate (a partner without a certificate: that one session). In both cases also the
  author's other sessions with the same certificate.
- There is no acknowledgement. A notice handed to the server counts as sent, also when
  nobody was there to read it.
- A sender sends at most one notice per 2 seconds with a burst of 10 and queues the rest.
  Receivers enforce the same limit per sender (per certificate, or per session for a sender
  without one) and count a notice with its first packet.

### Packet

Every packet is one line of JSON, a line feed (`0x0A`) and a slice of the notice document:

    {"v":1,"r":<document id>,"i":<slice index>,"last":<bool>}\n<slice bytes>

- `v`: packet version, `1`. A higher `v` is dropped; `0` is malformed. Unknown entries in the
  line are ignored.
- `r`: any number that tells the sender's documents apart. `i`: 0, 1, 2 … in order. `last`:
  true on the final slice. A document that fits is one packet with `i` 0 and `last` true.
- A packet is at most 1000 bytes (the server's plugin-data limit); a slice is at most 900
  bytes. A document is at most 11264 bytes (8 KiB body + 2048 bytes channel key + 1024), so
  at most 13 slices.
- A sender has one document on its way per receiver at a time. A slice with `i` 0 starts a
  new document and drops an unfinished one; a slice that does not continue the sender's
  document (wrong `r`, skipped `i`, too many bytes) is refused together with the document.

### Document

The reassembled bytes are one Bovnar document. Its size is checked before it is parsed.

| Entry | Type                              | Meaning                                                                                                                                                                                                  |
| ----- | --------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `v`   | unsigned integer                  | Layout version, `1`. A higher one is dropped                                                                                                                                                             |
| `t`   | string                            | `"edit"` or `"del"`. Any other kind is dropped                                                                                                                                                           |
| `c`   | string, at most 2048 bytes        | Channel key as in FR-16.24 (the channel path below the root, joined with `/`). Absent for a private chat                                                                                                 |
| `m`   | set `{k, ts}`                     | The message as **originally sent**: `k` 16 bytes, the reference key of FR-16.24; `ts` the author's send time in Unix ms. For a private chat the conversation part of the key is the fixed text `private` |
| `now` | unsigned integer                  | The author's clock in Unix ms when the notice is sent                                                                                                                                                    |
| `at`  | unsigned integer                  | When the change was made, Unix ms                                                                                                                                                                        |
| `rev` | unsigned integer                  | Revision, starting at 1 and rising by one with every edit; at most 100 for an edit. A deletion carries the last revision plus one                                                                        |
| `b`   | string, at most 8192 bytes        | Edit only: the complete new body as Mumble HTML, with every inline picture written as its reference `data-mumcord-image="…"` (the form of "Images as hash references"), never as data                    |
| `qk`  | list of 16-byte values, at most 8 | Quote keys of the earlier versions (FR-21.40). May be absent                                                                                                                                             |

Entries a receiver does not know are ignored. A document that fails any check is dropped as
a whole.

### What a receiver does

1. Plugin data from a blocked person never reaches this code.
2. **Sender check.** Look the message up by the conversation, `m.k` (compared with the key
   of the text as originally sent, also on a message that was edited since) and the time
   `own clock − (now − m.ts)`, within 5 seconds; of several the nearest, on a tie the older.
   The notice is carried out only when the certificate hash the **server** reports for the
   sending session equals the certificate hash stored for the author of that message. For a
   message written without a certificate it must come from the very session that sent the
   message on the current connection; once that session left, nobody can change it. A
   private notice is looked up in the chat with the sender (from the user's own other
   device: among the user's own private messages).
3. An edit is refused when the message is older than 24 hours plus 5 minutes, when `rev` is
   0 or above 100, when the change is not newer than the applied one (higher `rev` wins, on a
   tie the later `at`, on a further tie the larger reference key of the new text), when the
   message is deleted, when the sanitized body is empty or above 8 KiB, or when it would add
   or remove a picture, a full-size picture marker or a file card (an edit changes the text
   only). The body is sanitized like an incoming chat message; the pictures are restored
   from the receiver's own copy of the message.
4. A deletion has no time limit and is final: the text, pictures, file card and dismissed
   previews are erased at once and the row stays as the placeholder.
5. A notice for a message the receiver does not hold is not an error: a channel notice from
   a sender with a certificate enters the change log (phase B), and a deletion leaves a
   deletion marker, so the message cannot arrive later through history sync (FR-21.16).
6. Everything refused is counted (`Engine::message_change_refusals`) and nothing else: never
   shown, never logged with text, names, certificate hashes or references.

A change never notifies, never raises an unread count and never re-triggers a mention. The
deletion of a message that still counted as unread lowers the count.

**Private changes for a partner who was away** (phase B, FR-21.32). Private chats are never
synced. When an own private change is handed to the server while no session of the partner's
certificate receives it, the client remembers it (`chat_partner_change`) and sends it once more
when a session with that certificate says hello with `msgedit`, for up to 30 days after the
change. It is sent once: a second device of the partner that is offline then keeps the
original.

## Reaction notices (spec 27, phase B)

A client that reacts to a message, or takes its reaction back, tells the other Mumcord clients
with a **reaction notice**. Code: `crates/engine/src/react/` (`wire.rs` the format, `send.rs`
whom it goes to, `receive.rs` the checks). The transport, packet and slicing are exactly those of
"Change notices" above, with these differences. This section is the contract for other
implementations (mumbot, MB-27.5 and MB-27.6).

- Data id `mumcord.react`; sent only to sessions whose hello announced the feature `react`
  (the 17th name of the hello list). Receivers of a channel notice: the sessions that are in the
  channel or listen to it. Receivers of a private notice: every session with the partner's
  certificate. In both cases also the reactor's other sessions with the same certificate.
  Never broadcast, never a chat text: the original Mumble client and older Mumcord versions see
  nothing.
- A sender sends at most 2 notices per second with a burst of 20 and queues the rest;
  receivers enforce the same limit per sender (per certificate, or per session for a sender
  without one) and drop and count the excess. A sender merges quick clicks on one reaction:
  it sends the final state 1 s after the last click, and nothing if that is what it sent last.
- The document (layout version `v` 1; same size checks and envelope as a change notice, at most
  3072 bytes):

| Entry | Type                       | Meaning                                                                                                                                |
| ----- | -------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| `v`   | unsigned integer           | Layout version, `1`. A higher one is dropped                                                                                           |
| `t`   | string                     | `"add"` or `"rm"`. Any other kind is dropped                                                                                           |
| `c`   | string, at most 2048 bytes | Channel key as in FR-16.24. Absent for a private chat                                                                                  |
| `m`   | set `{k, ts}`              | The message as **originally sent** (also after edits); for a private chat the conversation part of the key is the fixed text `private` |
| `now` | unsigned integer           | The reactor's clock in Unix ms when the notice is sent                                                                                 |
| `at`  | unsigned integer           | When the reaction was added or removed, Unix ms (reactor's clock)                                                                      |
| `e`   | string, at most 64 bytes   | One emoji, UTF-8, in its fully-qualified form (`U+2764` alone becomes `U+2764 U+FE0F`)                                                 |

Entries a receiver does not know are ignored. A document that fails any check is dropped as a
whole.

### What a receiver does

1. **The reactor is the sender, never the document.** A notice names nobody; the reactor is the
   session that sent it, identified by the certificate hash the server reports for it
   (`cert:<hash>`), or for a guest without a certificate by its session. So a notice can only add
   or remove the sender's own reaction. Notices from blocked senders are dropped before this.
2. **Which message:** among the stored messages of that conversation with the key `m.k`, the one
   whose send time is nearest to `m.ts` wins and must lie within 5 s (the same matching as for
   change notices). A reaction for a message the receiver does not hold is stored and shown when
   the message arrives, for example through history sync.
3. **Limits:** an emoji that would be the 21st different one on a message, or the 11th of the
   same person on a message, is ignored. A string that is not exactly one emoji is refused.
4. **Deleted messages:** a notice for a message that is deleted, or that matches a deletion
   marker, is dropped and never stored or passed on.
5. **Same person on two devices:** the same certificate is the same person; reactions from either
   device count as theirs. If both change the same reaction at once, the later `at` wins, and on a
   tie "removed" wins.
6. **Guests:** a guest's reactions are accepted only as live notices from the session itself,
   stored with the guest's name, never written to the change log and never accepted second-hand.
   A guest can only remove reactions made in the current connection. A guest has no private
   reactions.
7. Everything refused is counted (`Engine::reaction_refusals`) and nothing else: never shown, never
   logged with emoji, references, names or certificate hashes.

A reaction never notifies: no sound, no unread count, no badge, no activity-log entry, no read-aloud.

**Private reactions for a partner who was away** (FR-27.52). Private chats are never synced. An own
private reaction that reached nobody is remembered and sent once, as its final state, when a
session with the partner's certificate that announced `react` says hello, for up to 30 days.

## Reactions in the changes list (spec 27, phase C)

Reactions of **channel** messages reach people who were offline through the same `changes` request
as edits and deletions (FR-16.49). Private chats and guests never take part.

### The change log

- Every client writes **first-hand** reactions into its change log: its own, and those it received
  as live notices from the reactor in channels it receives, whether or not it holds the message.
  One record per message, reactor and emoji: a newer state replaces the older record and gets a
  new sequence number `q`. The bot does the same (MB-27.5).
- **Second-hand** reactions (learned from another holder's list) are never written to the log, so
  a reaction is passed on by at most one holder after the reactor's own client. A bot never serves
  them (MB-27.6) and uses them for nothing else.
- Retention: a record "added" stays as long as the holder could keep the message; a record
  "removed" stays 90 days. A deletion of the message erases its reaction records together with its
  edit record, and a later reaction for it is dropped (deletion marker).

### Record format

In the `changes` answer a reaction is one more kind of record, with these entries:

    {q: <sequence>, t: "react", m: {k, ts}, at: <ms>, by: <certificate hash of the reactor>,
     e: <emoji>, on: <1 added, 0 removed>}

`by` is the **reactor's** certificate hash (not an author's), `e` the fully-qualified emoji (at
most 64 bytes), `on` `1` while the reaction is in place and `0` when it was taken back. `rev` and
`b` are `null` and `qk` is empty.

Holders list reaction records **only to requesters that announced the hello feature `react`**.
When a list holds any, every record in it (of all kinds) also carries `e` and `on`, `null` where
they do not apply; a list without reaction records keeps the layout older clients read, so older
requesters never see the new kind. Access is that of `list` (sharing on, the requester may read
the channel, channel messages only) and the records are limited to messages inside the time range
the requester may read from that holder, because a reaction says something about a person and
follows its message's visibility.

### What a requester does

- Records are taken with the `changes` requests a client already makes. A new device that never
  synced reads the log from the start (`reset: true`) and so receives the reactions still in place.
- A client also asks the reactor's own client for the reactions it holds second-hand, when that
  person is present.
- **Trust.** A record whose holder's certificate equals `by` comes from the reactor's own client
  (any device): it is **first-hand** and applied in full. A record from any other holder, the bot
  included, is **second-hand**. Hearsay may replace hearsay, never what the receiver got itself:

  | The receiver holds, for this reactor, message and emoji ... | Second-hand "added"                                   | Second-hand "removed"                                                        |
  | ----------------------------------------------------------- | ----------------------------------------------------- | ---------------------------------------------------------------------------- |
  | a first-hand state                                          | Ignored                                               | Ignored                                                                      |
  | a second-hand state                                         | Applied if its `at` is newer                          | Applied if its `at` is newer                                                 |
  | nothing                                                     | Applied, stored as second-hand with the holder's name | Stored as "removed", so an older "added" from elsewhere cannot bring it back |

  A first-hand record that arrives later for the same reactor, message and emoji replaces the
  second-hand state. Second-hand reactions count in the chips and their names show in the tooltip
  like others; the tooltip adds one line naming the holder (`reporters` in `engine-api.md`).
  The worst a dishonest holder can do is show a reaction under someone's name to people who were
  not there, and the tooltip names who said so.

- The same limits apply as to live notices (20 emoji per message, 10 per person, one emoji,
  nothing for deleted messages); records over them are ignored and counted.

## Compatibility

- Older Mumcord requesters never answer `chal`: they get no history from answerers with
  tokens (fail closed). Answerers without tokens still answer them while they are inside.
- Older Mumcord answerers do not know these rules and still answer listeners. Only updating
  them closes the leak on their side.
- Requesters before 0.11.0 ask for 7 days only. Holders of every version honor a `from` of
  `0`: a Mumcord client clamps it to its 7 days, so a new requester gets from an old client
  exactly what an old requester got.
- A holder without `hist2` (Mumcord before 0.11.0, or a bot) is asked with v1 only; a
  requester without `hist2` asks with v1 and is answered as before.
- The server forwards plugin data and can read it. That is accepted: the server admin sets the
  password anyway. Encrypting history to the requester's certificate is a possible later
  improvement and out of scope here.

## What mumbot needs

mumbot answers history requests for the channels it records, so it follows the same rules:

- Use the locked definition above, with parent channels.
- Track each person's physical channel separately from the channels they listen to, and answer
  locked channels only to people inside them, checked at `areq`, `hreq` and `get`; end open
  answers when the requester leaves.
- Take the channel tokens from its configuration (the tokens it logs in with). With at least
  one token, demand the password proof for locked channels exactly as described for the
  answerer, including the self `PermissionQuery` per challenge, the 10 s single-use nonce and the
  constant-time comparison; without tokens, answer on presence only.
- A bot that only listens to a locked channel is not inside it, so Mumcord requesters will not
  send it proofs: with tokens it can share a password channel's history only while it is
  inside that channel.
- Search (spec 16 phase D, MB-3, MB-7): answer `search` on the fast link and on
  `mumcord.history2` with the query rules and limits above, from a full-text index of the plain
  text, only within the time range the requester may read, newest first; answer `list` and
  `get` on `mumcord.history2` for the context of a hit (50 references, 20 messages, 64 KiB);
  never log or store the query.
- Changes (phase E, MB-7, MB-8): answer `changes` on both carriers from a change log with epoch
  and sequence numbers as above, with the read-back limit applied to edit bodies only; never
  serve or re-store (by backfill) a message that has a deletion marker.
- Edits and deletions (spec 21 section 10.1, MB-21.1 … MB-21.12): announce `msgedit`, verify
  live notices like a client, log only what it verified itself, send edited messages with `e`,
  treat `changes` answers of other holders as second-hand as in the table above (a second-hand
  deletion stops serving the message at once; the text goes when the author confirms or after
  an operator-set time), and never store or serve a deleted message or an earlier version.
- Reactions (spec 27, MB-27.1 … MB-27.10): announce `react`; take `mumcord.react` notices of the
  channels it records and store them with the message, keyed by the original reference; write
  first-hand reactions to its change log and serve them as `react` records on both carriers, only to
  requesters that announced `react`; never serve or re-store second-hand ones; erase a message's
  reactions with the message; never record private chats; log no emoji, reference, name or
  certificate hash.
