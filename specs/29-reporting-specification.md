# Mumcord · Feature 29 – Report a person or message · Specification

> Status: Ready to build · As of: 2026-12-08
> Sources: Apple App Review question on Mumcord Mobile 0.1.0 for iOS (Guideline 1.2, user-generated content: "content reporting and blocking mechanisms"); product decisions of 2026-12-08 (decision D-28 in `specs/05-mobile-app-specification.md`)
> Issues: Mumcord/mumcord-mobile#56 (iOS), #1039 (desktop, 0.13.0), Mumcord/mumcord-www#80 (report service), Mumcord/mumcord-www#81 (privacy policy)
> Builds on: `specs/03-comfort-polish-specification.md` (blocking), `specs/05-mobile-app-specification.md` (section 4.15), `crashreports/` in Mumcord/mumcord-www (crash.mumcord.app)
> Numbering: file number 29 → requirement IDs `FR-29.x` and `AC-29.x`. This document is the **shared contract** for the iOS app, the desktop (milestone 0.13.0) and the report service on crash.mumcord.app.

## 1. Goal & context

Mumcord lets people block others, but not report them. Apple asks every app with user-generated content for a way to report objectionable content and the people who post it. A standard Mumble server has no reporting function, and Mumcord stays client-only.

**A person or a chat message can be reported to the Mumcord team.** The report goes to the Mumcord report service on crash.mumcord.app. The reporter sees exactly what is sent before sending it, and reporting also blocks the person for the reporter.

What exists: crash.mumcord.app already takes crash reports with validation (`src/validate.ts`), body limits, rate limits per client address (the address is never stored), retention, an admin page behind passkeys or password plus TOTP, and a channel card through the mumbot webhook (`src/mumbot.ts`). The engine and bridge already know a person's name, certificate hash, registered state and comment, and the text and time of a message. No engine change is needed.

## 2. Scope

### 2.1 In scope

- "Report" for a person and for a chat message (channel chat and private chat), with reason, optional comment, optional email, a preview of exactly what is sent, and a short report number afterwards.
- A new endpoint and an admin list on crash.mumcord.app.
- Reporting blocks the person for the reporter (existing block).
- Platforms: the iOS app (App Review) and the desktop in 0.13.0. Android: not planned for now (product decision of 2026-12-08; Mumcord/mumcord-mobile#57 closed).

### 2.2 Out of scope

- Reporting in the Android app. Not planned for now.
- Delivery to the server's own moderators (for example through a mumbot module). Not now (product decision of 2026-12-08).
- Reporting a channel, a server, a stream, a camera picture, a file or an avatar image. A person report carries name and comment text, not the avatar image.
- Any action on the server: the Mumcord team cannot kick, ban or delete anything on third-party servers.
- Answers inside the app. The only answer channel is email, if the reporter gives one.
- The content filter (separate feature: Mumcord/mumcord-mobile#58, #1040).

## 3. Roles & permissions

- **Reporter**: anyone connected to a server; no permission needed. Cannot report themselves.
- **Mumcord team**: signed-in users of the crash.mumcord.app admin page.

## 4. Functional requirements

### 4.1 Client (iOS and desktop)

- **FR-29.1** Entry points. "Report" is an entry of
  - the person's menu and person sheet: long-press on a person wherever people are listed (on the phones: the channel list and the voice view), and the person sheet itself (on the desktop: the person's context menu and profile card);
  - the message menu: long-press or "more" on a chat message in a channel chat or a private chat (on the desktop: the message's context menu).
  It is not offered for the user's own entry or own messages. In addition, About has a "Report abuse" row that opens the legal notice on mumcord.app, until a dedicated abuse address exists.
- **FR-29.2** What is reported. A **person report** covers the person: name, certificate hash if known, registered or not, and their comment as plain text. A **message report** covers one message: its text as plain text, its time and whether it was in a channel or a private chat, plus its author as in a person report.
- **FR-29.3** Report sheet. Fields: reason (required, one of: Spam, Harassment, Hate, Sexual content, Violence or threats, Other), comment (optional, at most 500 characters, with a counter), email "if you want an answer" (optional, checked for the form `x@y.z`, at most 254 characters). Below the fields the note: "Mumble servers have no built-in report function. Your report goes to the Mumcord team, not to the server's operator. We can't delete anything on this server, but we'll check it within 24 hours and contact the operator where possible." Button "Review report".
- **FR-29.4** Preview. "Review report" shows exactly what will be sent, one readable row per payload field (section 5), in the same pattern as the opt-in crash report sheet; long text is shown in full, scrollable. Buttons "Send report" and "Back". Nothing leaves the device before "Send report".
- **FR-29.5** Sending. The client posts the payload to `https://crash.mumcord.app/api/v1/abuse-reports` (the address comes from the build configuration, as for crash reports). On `201` it shows "Report sent · number ‹id›". On `429` it says "Too many reports, try again later"; on other errors or without network it says the report was not sent and offers "Try again". Nothing is queued for later.
- **FR-29.6** Blocking. After a report was sent, the reported person is blocked for the reporter with the existing block; the success screen says "‹name› is blocked for you" with "Undo block". When the person is no longer on the server (a message report about an earlier message), the report is still sent, but nobody can be blocked; the success screen says the person was not blocked.
- **FR-29.7** Privacy. The payload never contains the reporter's name, certificate or certificate hash, server login, or anything from other chats. The client keeps no list of sent reports.
- **FR-29.8** Untrusted input. Names, comments and message texts are converted to plain text (HTML removed, entities decoded, control characters except line breaks removed) before they enter the payload and the preview. Longer texts are cut to the limits of section 5 at a character boundary with "…", and `truncated` is set.
- **FR-29.8a** Client limit. A client sends at most 5 reports in 10 minutes, on top of the service's limits (FR-29.10); a sixth report in that time shows "Too many reports, try again later" without contacting the service.

### 4.2 Report service on crash.mumcord.app

- **FR-29.9** Endpoint `POST /api/v1/abuse-reports`, JSON body of section 5. Body limit 16 KiB; validation in the style of `src/validate.ts` (unknown fields rejected, types and limits checked).
- **FR-29.10** Rate limits per client address (used in memory only, never stored, as for crash reports): 3 per minute and 20 per day.
- **FR-29.11** Storage in the service's SQLite: the payload fields, the received time, the id, status (`open`, `in_progress`, `closed`), a note, and who changed status or note and when. No IP address.
- **FR-29.12** Admin page: a "Reports" list (newest first, filter by status, count of open reports) and a detail view with all fields, status change and note. Same login as the crash reports.
- **FR-29.13** Notification: a mumbot webhook card per new report to `MUMBOT_CHANNEL`: "New abuse report ‹id› · ‹reason› · ‹server host›" with a link to the admin page. No comment, message text, names or email in the card.
- **FR-29.14** Retention: a report is deleted 90 days after it arrived (`ABUSE_REPORT_RETENTION_DAYS`, default 90), email included.
- **FR-29.15** The team checks every report within 24 hours (the promise in FR-29.3) and answers only by email, only when an email was given.
- **FR-29.16** Logs contain ids, counts and errors, never report contents, names, emails or certificate hashes.

## 5. Wire contract: `POST /api/v1/abuse-reports`

Request: `Content-Type: application/json`, UTF-8, at most 16 KiB. Strings are plain text (FR-29.8).

```json
{
  "v": 1,
  "reason": "harassment",
  "comment": "Keeps sending this to everyone.",
  "email": "me@example.org",
  "server": { "host": "voice.example.org", "port": 64738, "name": "Example Voice" },
  "channel": "Lobby",
  "target": {
    "name": "SomeUser",
    "cert_hash": "0123456789abcdef0123456789abcdef01234567",
    "registered": false,
    "comment": "Their profile comment, as plain text"
  },
  "message": { "text": "The reported message", "sent_at": "2026-12-08T09:58:12Z", "chat": "channel" },
  "truncated": false,
  "client": { "app": "mumcord-mobile", "version": "0.2.0", "platform": "ios", "os_version": "18.2" }
}
```

All lengths in this table are counted in Unicode code points (a `String`'s `unicodeScalars` on iOS, `[...text].length` in JavaScript), the same way on the clients and the service, so that a text cut by the client is never refused for its length.

| Field | Rule |
|---|---|
| `v` | required, `1` |
| `reason` | required, one of `spam`, `harassment`, `hate`, `sexual`, `violence`, `other` |
| `comment` | optional (null), ≤ 500 characters |
| `email` | optional (null), ≤ 254 characters, exactly one `@`, no spaces |
| `server.host` | required, ≤ 253 characters (host name or IP address as entered) |
| `server.port` | required, integer 1 … 65535 |
| `server.name` | optional (null), ≤ 128 characters (the server's name in the app) |
| `channel` | optional (null), ≤ 128 characters: the channel of a channel message, else the person's channel |
| `target.name` | required, ≤ 128 characters |
| `target.cert_hash` | optional (null), 40 lowercase hex digits |
| `target.registered` | required, boolean |
| `target.comment` | optional (null), ≤ 1,000 characters |
| `message` | null for a person report; for a message report: `text` (required, ≤ 2,000 characters), `sent_at` (required, RFC 3339 UTC), `chat` (`channel` or `private`) |
| `truncated` | required, boolean: the client shortened a text |
| `client.app` | required, `mumcord-mobile` or `mumcord` (desktop) |
| `client.version` | required, ≤ 64 characters, `[0-9A-Za-z.+-]` |
| `client.platform` | required, one of `ios`, `android`, `windows`, `macos`, `linux`, `freebsd` |
| `client.os_version` | optional (null), ≤ 128 printable ASCII characters |

Responses:

| Status | Body |
|---|---|
| `201` | `{"id":"7KQ2XD","received_at":"2026-12-08T10:15:00Z"}` – `id`: 6 characters of Crockford base32 (`0-9`, `A-Z` without `I`, `L`, `O`, `U`), shown to the reporter as is |
| `400` | `{"errors":["reason must be one of …", …]}` |
| `413` | `{"error":"body too large"}` |
| `429` | `{"error":"rate limited"}`, header `Retry-After` in seconds |

## 6. Non-functional requirements

- No report content, names, emails or certificate hashes in any log (client or service).
- The client contacts the service only on "Send report"; this is the only outbound contact the feature adds.
- All texts translated like the rest of each app; screen-reader labels on every control; the sheet works with large fonts.
- TLS with the app's usual certificate checks.

## 7. Acceptance criteria

- **AC-29.1** (client) A message report from the message menu, with reason and comment, shows the preview with every payload field; after "Send report" the service fixture receives exactly that payload, the app shows the returned number, and the person is blocked for the reporter.
- **AC-29.2** (client) A person report from the person sheet (and from a long-press in the channel list) sends `message: null` and the person's fields.
- **AC-29.3** (client) A message text over 2,000 characters is cut with "…" and `truncated` is `true`; HTML in names, comments and texts arrives as plain text.
- **AC-29.4** (client) A `429` shows "Too many reports, try again later"; no network shows "not sent" with "Try again"; nothing is sent later on its own. A sixth report within 10 minutes shows the same message without a request to the service.
- **AC-29.4a** (client) A message report about an author who has left the server is sent, the success screen says the person was not blocked, and nothing is blocked. A comment of 500 code points made of emoji is accepted by the service. About → "Report abuse" opens the legal notice on mumcord.app.
- **AC-29.5** (service) Valid payloads are stored and answered with `201` and an id; unknown fields, wrong types and over-long fields give `400`; bodies over 16 KiB give `413`; the fourth report of one address within a minute gives `429`.
- **AC-29.6** (service) The admin list shows new reports as open; status and note can be changed and are recorded with who and when; the webhook card carries no comment, text, name or email; reports older than 90 days are deleted.

## 8. Decisions

- **D-29.1** Reporting is built for iOS (App Review) and the desktop (0.13.0); Android is not planned for now (product decision of 2026-12-08).
- **D-29.2** Reports go only to the Mumcord team through crash.mumcord.app. No delivery to the server's moderators for now (product decision of 2026-12-08).
- **D-29.3** The reporter stays anonymous to the Mumcord team: no name, certificate or address is sent or stored; only what they type in comment or email identifies them.
- **D-29.4** Reporting also blocks the person; "Undo block" is offered at once.
- **D-29.5** No avatar image in the report; no in-app answers; nothing queued on the device.

## 9. Open points & risks

- **Privacy policy.** mumcord.app/privacy needs a "Reports" section (what is sent, to whom, retention 90 days) before the iOS build with reporting goes to review (Mumcord/mumcord-www#81).
- **24-hour promise.** Needs someone on the Mumcord team watching the card channel every day.
- **No action on the server.** The team can only contact the operator where a contact is known; App Review may ask for more. Delivery to the server's moderators can be added later.
