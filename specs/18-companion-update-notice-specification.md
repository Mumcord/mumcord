# Mumcord · Feature 18 – Companion update notice for admins · Specification

> Status: Draft for review (open questions in section 13 carry defaults, so building can start) · As of: 2026-12-02
> Sources: issue #962 ("Notify server admins about mumbot and mumpeer updates"), issue #959 (relay version in the announcement), issue #956 (a problem that depended on the relay version)
> Builds on: `specs/01-foundation-specification.md` (stack, update check, locales, accessibility), `specs/04-mumpeer-relay-specification.md` (the optional relay), `specs/10-admin-moderation-specification.md` (admin rights at the root channel, FR-10.54), `specs/12-ssd-write-reduction-specification.md` (durability rules). All decisions there stay valid.
> Numbering: file number 18 → requirement IDs `FR-18.x` and `AC-18.x`. Standalone feature of milestone 0.11.0, not a roadmap epic. Base branch: `milestone/0.11.0`.

## 1. Goal & context

Mumbot (music, plugins, history, relay announcements) and Mumpeer (the relay for direct connections) are optional companion services. They live in their own repositories (Mumcord/mumbot, Mumcord/mumpeer) and are run by whoever runs the Mumble server. Mumcord works fully without them, and nothing is ever required on the Mumble server itself.

When a companion is outdated, the effects are hard to see from the outside: a feature quietly behaves differently or does not appear at all (example: #956, where the relay version mattered). The person who could fix it — the server admin — usually does not know that a newer version exists.

This feature tells exactly that person. When Mumcord is connected to a server on which the user has admin rights, and a Mumbot or Mumpeer on that server is older than the latest published release, Mumcord shows the running version, the latest version and a link to the release notes. Everyone else sees nothing new.

What exists today (verified in the code):

- **Mumbot's version is already known.** The bot's greeting to Mumcord clients carries a `bot` object with its version. Mumcord reads it, limits it to 32 plain characters and keeps it per bot (`crates/engine/src/mumcord.rs:64`, `:108-114`, `:165`). Mumbot has sent this since version 0.4.0, so **no new Mumbot release is needed**. The version already reaches the UI with the person data (`src-tauri/src/commands/people.rs:130-131`), but no screen shows it yet: the server info lists bots by name only (`ui/src/features/p2p/RelayRows.tsx:109`).
- **Mumpeer's version is already known, on current companions.** It arrives as the optional field `rv` of the relay announcement (`crates/p2p/src/peer.rs:179`, `:503`), also limited to 32 plain characters (`crates/p2p/src/peer.rs:168`), and is shown in the server info as "Mumpeer version" (`ui/src/features/p2p/RelayRows.tsx:126`, text in `ui/src/locales/en/p2p.json:14`). The field is only sent by Mumpeer 0.3.2 or newer announced through Mumbot 0.6.1 or newer; with anything older the version is unknown.
- **Mumcord has its own update check.** It asks the GitHub releases list of the Mumcord repository (`src-tauri/src/updater.rs:28`), only after the user agreed (`src-tauri/src/updater.rs:234`; the setting has the three states "not asked yet", "yes" and "no", `crates/store/src/settings.rs:503-507`), ignores pre-releases on the stable channel (`src-tauri/src/updater/release.rs`) and can be pointed at a local fake source for tests (`MUMCORD_UPDATE_URL`, `src-tauri/src/updater.rs:32`).
- **Admin rights are already known.** The server tells Mumcord which rights the user holds at the root channel; the server info lists them in its Admin section (`ui/src/features/admin/permissions.ts:92-118`, engine data in `crates/engine/src/session/types.rs:135`).
- **External links** already go through one guarded path that only allows web and mail links (`src-tauri/src/commands/links.rs:136`).

So the feature is mostly a combination of things Mumcord already has. The only new outbound traffic is two small, anonymous requests to GitHub, and only for users who already allowed update checks.

## 2. Scope

### 2.1 In scope (MVP)

- A check for the latest stable release of Mumbot and Mumpeer, behind the existing "Check for new versions" consent.
- A rule for who counts as an admin, based on rights Mumcord already knows.
- Server info: a new "Mumbot version" row, and an "update available" hint with a release-notes link on the Mumbot and Mumpeer version rows — the hint for admins only.
- One quiet, dismissible notice in the main window for admins of a server with an outdated companion.
- Dismissal remembered per server, per companion and per version.
- Stronger wording when the newer release is marked as a security update.
- A local fake "latest version" source for tests, without any internet access.
- Translations for all shipped locales through the normal process.

### 2.2 Out of scope / later

- **No automatic update of companions.** Mumcord never updates, restarts or configures Mumbot or Mumpeer. It only informs.
- **No notice for people without admin rights**, in any form.
- No message to other admins, no chat message, no server-side storage. Each admin's Mumcord decides for itself.
- No activity-log entry, no operating-system notification and no sound (Q6).
- No "check now" button for companions and no separate on/off switch (Q5).
- No "minimum supported companion version" warnings (for example "this Mumcord needs Mumbot 0.6 or newer"). That is a different feature.
- No notice for other bots or third-party companions; only products named Mumbot and the relay Mumpeer.
- Mobile apps (Android, iOS): desktop only in this feature.
- No change to Mumbot, Mumpeer or any Mumble server.

## 3. Roles & permissions

**Decision: an admin is anyone who holds the Write permission on the root channel of that server.**

Why this rule (the issue offered three options):

| Option | Checkable by Mumcord? | Verdict |
|---|---|---|
| SuperUser only | No dedicated signal for one's own account | Too narrow: most servers are run day to day by people in an admin group, not by the SuperUser login |
| Members of the `admin` group | No — a standard Mumble server does not tell a client its own group memberships | Not checkable without extra server requests; group names can also be renamed |
| **Write permission on the root channel** | **Yes — already known** (`write` in `ui/src/features/admin/permissions.ts:96`) | **Recommended.** In Mumble, Write on the root channel is the "may change everything" right. SuperUser has it automatically, and the default `admin` group has it too, so this one rule covers both other options |

In plain words: if the server lets you edit the permissions of the whole server, you are the person who can also get its companions updated.

| Role | Sees | Enforced by |
|---|---|---|
| Admin (Write on root channel) | "Mumbot version" and "Mumpeer version" rows, the "update available" hint, the notice | Mumcord, from the rights the server reported for the root channel |
| Any other user | "Mumbot version" and "Mumpeer version" rows as plain versions; no hint, no notice | Mumcord; the update information is never handed to the UI for non-admins (FR-18.4) |

The rule is evaluated per server and per connection. If the rights change while connected (the server reports new rights), the notice and hints appear or disappear accordingly. Nothing about this is visible to the server.

## 4. Functional requirements

### 4.1 Knowing the running versions

- **FR-18.1** The running Mumbot version of a server is the version reported in the greeting of a connected bot whose product name is "Mumbot" (compared without regard to upper/lower case). Bots with another product name are ignored. If several Mumbots are connected, each is evaluated on its own; the notice and the row use the **oldest** running version, because that is the one that needs attention.
- **FR-18.2** The running Mumpeer version of a server is the `rv` value of the relay announcement, exactly as the server info already shows it.
- **FR-18.3** Version texts from the server are untrusted input. They keep their existing limits (at most 32 printable plain characters) and are only ever shown as plain text. For comparing, a version must parse as a normal version number (`major.minor.patch`, optional leading `v`, optional pre-release suffix). A version that does not parse is treated as **unknown** (FR-18.12) and never causes an error.

### 4.2 Who is told

- **FR-18.4** Update information (latest version, "outdated" state, release link) is computed in the backend and delivered to the UI only for servers on which the user holds Write on the root channel. For all other servers the backend delivers nothing, so no UI code path can show it by mistake.
- **FR-18.5** When the user's rights change during a connection, the state is re-evaluated at once: gaining Write shows the hints and, if applicable, the notice; losing Write removes them.

### 4.3 Knowing the latest versions

- **FR-18.6** Mumcord asks for the latest version only when **all** of these are true: the user's update-check consent is "yes"; Mumcord is connected to at least one server where the user is an admin (section 3); that server has a Mumbot or a relay. A user who is not an admin anywhere, or who uses servers without companions, never causes a request. For Mumbot the request is made even when the running version is unknown, because a Mumbot without a version is always old (FR-18.12).
- **FR-18.7** The request is exactly one of these two, depending on which companion is present:
  - `GET https://api.github.com/repos/Mumcord/mumbot/releases?per_page=30`
  - `GET https://api.github.com/repos/Mumcord/mumpeer/releases?per_page=30`

  It goes to GitHub and to nobody else, over TLS with normal certificate checks, using the same network path, timeouts and "public addresses only" rule as the app's own update check. It carries the same headers as that check (a `User-Agent` of the form `Mumcord/<app version>`) and nothing else: no server address, no server name, no user name, no certificate, no running companion version, no install identifier, no cookies.
- **FR-18.8** From the answer Mumcord picks the **highest stable version**: drafts are skipped, releases flagged as pre-release by GitHub are skipped, and versions with a pre-release suffix (such as `0.7.0-rc.1`) are skipped. This is the same selection the app's own stable channel uses and should reuse that code. The app's update channel setting does not apply here: companions are always compared against stable releases.
- **FR-18.9** A companion is **outdated** when its running version parses and is lower than the highest stable version. It is **up to date** when it is equal or higher (a server running a newer pre-release or a self-built newer version is never nagged).
- **FR-18.10** Caching and rate limits: the result per companion (latest version, release tag, security marker, time of the check) is stored locally and reused for **24 hours** across all servers and app restarts. Within those 24 hours no new request for that companion is made, however many servers are connected or reconnected. After a failed request (offline, timeout, GitHub error or rate limit) the next attempt for that companion is made no earlier than **1 hour** later. This caps the traffic at 2 successful requests per day and at most 48 attempts per day in the worst case, far below GitHub's anonymous limit of 60 per hour.
- **FR-18.11** When the check is not possible — consent is "no" or "not asked yet", the device is offline, or GitHub does not answer — Mumcord stays silent: no notice, no hint, no error message. A cached result that is older than 24 hours is still used for display until a fresh one arrives, but only up to **7 days**; after that it is discarded and nothing is shown. Failures are written to the log without any server or user data.

### 4.4 Unknown versions

- **FR-18.12** If a companion is present but its version is unknown, Mumcord shows **no notice**. For admins only, the version row in the server info shows a quiet hint instead (section 5.1):
  - Mumbot present but without a readable version: Mumbot has reported its version since 0.4.0, so such a bot is certainly old. The row says the version is unknown and that an update is recommended, and links to the latest release.
  - Relay present but without `rv`: this means Mumpeer is older than 0.3.2 or the announcing Mumbot is older than 0.6.1. The row says exactly that. If the Mumbot of the same server is itself shown as outdated, the Mumbot hint already covers it and the relay row only says "Unknown".

  Non-admins keep seeing what they see today.

### 4.5 Showing and dismissing

- **FR-18.13** For an admin of a server with at least one outdated companion, Mumcord shows one notice per server (section 5.2) after connecting, as soon as rights, running versions and latest versions are known. It lists every outdated companion of that server, each with running version, latest version and a "Release notes" action.
- **FR-18.14** The notice has a "Dismiss" action. Dismissing is remembered **per server, per companion and per latest version**: the same admin is not told again about Mumbot 0.6.1 on that server, also not after a restart. When a newer version is released later, the notice returns once for that version. Dismissing on one server does not affect other servers.
- **FR-18.15** A notice that is neither dismissed nor acted on stays until the server is disconnected and returns at the next connection. It never opens a dialog, never takes keyboard focus, plays no sound and triggers no operating-system notification.
- **FR-18.16** The hints in the server info (section 5.1) are **not** affected by dismissal: an admin who opens the server info always sees the current state. This is the permanent place; the notice is only the nudge.
- **FR-18.17** When the companion is updated while connected (the bot reconnects with a new version, or a new relay announcement arrives), notice and hints update at once and disappear when nothing is outdated any more.
- **FR-18.18** When the server is removed from the server list, its dismissals are removed with it.

### 4.6 Security updates

- **FR-18.19** A stable release counts as a **security update** when its title or its notes contain the marker `[security]` (upper/lower case ignored). Mumcord only looks for this marker; it never displays release text from GitHub.
- **FR-18.20** If **any** stable release newer than the running version carries the marker, the notice and the row use the security wording (section 5.3) and a warning icon instead of the neutral one. Everything else is identical, including the "Dismiss" action: Mumcord informs, it does not force.
- **FR-18.21** A security notice is shown even if the admin dismissed an earlier, non-security version of the same companion (this follows from FR-18.14, because the latest version differs). If the admin dismissed exactly this version, it stays dismissed.

### 4.7 Links

- **FR-18.22** "Release notes" opens the release page of the latest stable version in the user's browser: `https://github.com/Mumcord/mumbot/releases/tag/<tag>` or `https://github.com/Mumcord/mumpeer/releases/tag/<tag>`. Mumcord builds this address itself from the fixed repository address and the release tag; the tag is accepted only if it consists of letters, digits, dots, hyphens and at most 40 characters, otherwise the link goes to the general releases page of that repository. No address from the server and no address from the GitHub answer is ever opened.
- **FR-18.23** The link is opened through the existing external-link path (`open_link`, `src-tauri/src/commands/links.rs:136`), with its existing rules. The UI never talks to the network itself.

### 4.8 Consent

- **FR-18.24** No new consent question and no new switch. The companion check is covered by the existing "Check for new versions" consent, and that consent's explanation is extended by one sentence so the user knows about it (section 5.4). "No" and "not asked yet" both mean: no companion request, ever.
- **FR-18.25** Turning update checks off stops companion requests immediately and hides notice and hints; the cache is deleted. Turning them on again starts fresh.

## 5. UI & UX

### 5.1 Server info

Location: the server info panel (`ui/src/features/servers/ServerInfoPanel.tsx`), in the rows that already show Mumbot and the relay (`ui/src/features/p2p/RelayRows.tsx`).

- New row **"Mumbot version"**, directly below the existing "Mumbot" row, shown whenever a Mumbot is connected. It shows the running version to everyone, like "Mumpeer version" does today. With several Mumbots of different versions it shows the oldest and the newest ("0.4.1 – 0.6.1").
- For admins, both version rows can carry a hint behind the version:

```text
 Everyone (today, plus the new Mumbot row)
 ┌────────────────────────────────────────────────────────────┐
 │ Mumbot            Jukebox                                  │
 │ Mumbot version    0.4.1                                    │
 │ Mumpeer version   0.3.0                                    │
 └────────────────────────────────────────────────────────────┘

 Admin, both outdated
 ┌────────────────────────────────────────────────────────────┐
 │ Mumbot            Jukebox                                  │
 │ Mumbot version    0.4.1 · Update available: 0.6.1          │
 │                   Release notes ↗                          │
 │ Mumpeer version   0.3.0 · Update available: 0.3.2          │
 │                   Release notes ↗                          │
 └────────────────────────────────────────────────────────────┘

 Admin, up to date
 │ Mumbot version    0.6.1 · Up to date                       │

 Admin, version unknown
 │ Mumbot version    Unknown · Update recommended             │
 │                   Release notes ↗                          │
 │ Mumpeer version   Unknown · Needs Mumpeer 0.3.2 and        │
 │                   Mumbot 0.6.1 or newer to be shown        │
```

- "Up to date" is shown to admins only when a fresh or cached latest version is known; without one (update checks off, offline) the row shows just the version, exactly as for everyone else.
- The hint is text plus a small icon, never colour alone.

### 5.2 The notice

One quiet notice in the main window, in the style and position of the existing passive notices (`ui/src/features/updates/UpdateToast.tsx`, `ui/src/features/app/CrashNotice.tsx`, mounted in `ui/src/app/mounts.tsx`). It does not cover content and does not block anything.

```text
 ┌──────────────────────────────────────────────────────────────┐
 │ ⓘ  Updates available for "Raid Night"                        │
 │                                                              │
 │    Mumbot 0.4.1 is running. 0.6.1 is available.              │
 │    [Release notes ↗]                                         │
 │    Mumpeer 0.3.0 is running. 0.3.2 is available.             │
 │    [Release notes ↗]                                         │
 │                                                              │
 │    You see this because you can administer this server.      │
 │                                                    [Dismiss] │
 └──────────────────────────────────────────────────────────────┘
```

- With one outdated companion, the title names it: `Update available for Mumbot on "Raid Night"`.
- With several connected servers, there is one notice per affected server, stacked like the existing notices; each names its server.
- "Dismiss" dismisses every companion listed in that notice for its listed version (FR-18.14). There is no separate close button: one action, one meaning.
- The server name comes from the user's own server list entry and is shown as plain text.

### 5.3 Wording

English source texts. Placeholders in braces.

| Place | Text |
|---|---|
| Row label | `Mumbot version` (new) · `Mumpeer version` (exists) |
| Row hint, outdated | `Update available: {latest}` |
| Row hint, outdated, security | `Security update available: {latest}` |
| Row hint, up to date | `Up to date` |
| Row hint, Mumbot unknown | `Unknown` · `Update recommended` |
| Row hint, Mumpeer unknown | `Unknown` · `Needs Mumpeer 0.3.2 and Mumbot 0.6.1 or newer to be shown` |
| Link | `Release notes` (screen-reader text: `Release notes for {product} {latest}, opens in your browser`) |
| Notice title, one companion | `Update available for {product} on "{server}"` |
| Notice title, several | `Updates available for "{server}"` |
| Notice title, security | `Security update available for {product} on "{server}"` / `Security updates available for "{server}"` |
| Notice line | `{product} {running} is running. {latest} is available.` |
| Notice line, security | `{product} {running} is running. {latest} fixes a security problem.` |
| Notice reason | `You see this because you can administer this server.` |
| Notice action | `Dismiss` |
| Consent explanation, added sentence | `On servers you administer, Mumcord also checks for new versions of Mumbot and Mumpeer.` |

The product names "Mumbot" and "Mumpeer" are not translated. Tone: informative, never alarming; the security wording states a fact and does not tell the admin what to do.

### 5.4 Consent texts

The added sentence from the table goes into the two places where the consent is explained today: the first-run question "Check for new versions?" (`ui/src/features/app/UpdateCheckPrompt.tsx`, `ui/src/locales/en/appwindow.json:31`) and the helper text of the same switch in Settings → Updates. Users who already answered are not asked again: the purpose is the same (learning about new versions from the same source, GitHub), and the sentence is visible in the settings.

### 5.5 Accessibility and design

- The notice is announced politely to screen readers (a status region, not an alert) and never takes focus. The security variant is announced the same way; it differs in words and icon.
- Everything is reachable and operable by keyboard: the release-notes links and "Dismiss" are normal buttons/links in the tab order with visible focus.
- Links say that they open the browser, in their accessible name.
- Meaning is never carried by colour alone; icons have text equivalents.
- No motion beyond the existing notice appearance, which respects the system's reduced-motion setting.
- Light and dark theme, system scaling, long server names (truncated with the full name available to assistive technology) and long translated texts (the notice wraps, it does not cut off) are supported.
- Screenshots (dark and light) of the server info rows and the notice go to `docs/images/screenshots/` with the pull request.

### 5.6 Translations

All new texts are translated into every shipped locale through the normal process (27 locale folders in `ui/src/locales/` on the base branch at the time of writing; 28 once the locale currently in work has landed — the rule is "all shipped locales", not a fixed number). The texts live with their neighbours: row texts in the `p2p` namespace, the consent sentence in `appwindow` and the settings namespace. Version numbers and product names are inserted unchanged. The human quality pass is tracked globally in #291.

## 6. Audio & network

- No change to audio, codecs or the Mumble protocol. No message is sent to the Mumble server, to Mumbot or to Mumpeer because of this feature; Mumcord only reads what they already announce.
- Works against any unmodified standard Mumble server. On a server without companions the feature is simply invisible.
- New outbound traffic: only the two GitHub requests of FR-18.7, under the conditions of FR-18.6 and the limits of FR-18.10.
- The UI never talks to the network; the check runs in the backend next to the app's own update check.

## 7. Data & state model

| Entity | Field | Type | Required | Rules/notes |
|---|---|---|---|---|
| App settings (existing) | update-check consent | not asked / yes / no | yes | Reused unchanged; gates everything (FR-18.24) |
| Companion release cache (new, global, one entry per companion) | `companion` | `mumbot` or `mumpeer` | yes | Key |
| | `latest_version` | text | yes | Highest stable version, validated |
| | `tag` | text | yes | Release tag for the link, validated (FR-18.22) |
| | `security_versions` | list of versions | yes | Stable versions that carry the `[security]` marker; needed for FR-18.20 because it depends on the running version |
| | `checked_at` | timestamp | yes | Time of the last successful check |
| | `last_attempt_at` | timestamp | no | Time of the last attempt, for the 1-hour retry rule |
| Dismissal (new, per server) | `server_id` | server id | yes | Reference to the saved server; removed with it (FR-18.18) |
| | `companion` | `mumbot` or `mumpeer` | yes | |
| | `version` | text | yes | The latest version that was dismissed; one row per server and companion, overwritten by a later dismissal |

The cache holds nothing about any server or person. The dismissal table holds a server reference and a version — no names, no addresses. The dismissal table is a new table added by an appended database migration, modelled on the existing per-server table for plugin suggestions (`crates/store/src/db.rs:460`). Both writes are rare (at most a few per day) and follow the existing durability rules (Spec 12).

Decision flow per connected server:

```mermaid
flowchart TD
    A[Connected, rights and announcements known] --> B{Write on root channel?}
    B -- no --> Z[Show nothing new]
    B -- yes --> C{Mumbot or relay present?}
    C -- no --> Z
    C -- yes --> D{Update-check consent = yes?}
    D -- no --> Z
    D -- yes --> E{Cache younger than 24 h?}
    E -- yes --> G
    E -- no --> F[Ask GitHub, at most once per companion;<br/>on failure retry after 1 h, keep old cache up to 7 days]
    F --> G{Running version known?}
    G -- no --> H[Row hint only: Unknown]
    G -- yes --> I{Running lower than latest stable?}
    I -- no --> J[Row: Up to date]
    I -- yes --> K[Row hint: Update available]
    K --> L{Dismissed for this server,<br/>companion and version?}
    L -- yes --> M[No notice]
    L -- no --> N[Show notice]
```

## 8. Technology & architecture

Recommendation in one sentence: **reuse the app's own update check for everything it already does (consent, network path, release selection, test override) and add only a small companion part next to it.**

- **Backend (`src-tauri`)**: a new small module beside the updater (`src-tauri/src/updater/`) that fetches and caches the two release lists, reusing the existing fetcher and the existing stable-release selection and version parsing (`src-tauri/src/updater/release.rs`). It combines three inputs — rights at the root channel, running versions, cached latest versions — into one state per server and pushes it to the UI as an event, plus one command to dismiss. Bindings are generated with tauri-specta as usual.
- **Engine and p2p crates**: no protocol change. They already provide the bot version, the relay version and the root-channel rights.
- **Store**: the cache (global) and the dismissal table (per server), see section 7.
- **UI**: the two rows in `RelayRows.tsx` and one new notice component next to the existing update components (`ui/src/features/updates/`), mounted with the other notices. State access is kept separate from presentation.
- **Why GitHub releases and not a version file of our own?** The issue asked this. GitHub releases are recommended: Mumcord already uses exactly this source and code for itself, both companion repositories already publish there with matching version tags (`v0.6.1`, `v0.3.2`), and nothing new has to be hosted or kept in sync. A separate version file would be a new thing to maintain and a new place that could be wrong. The app's own check does not fetch such a file today, so there is nothing to piggyback on.
- **Test hook**: a new environment variable `MUMCORD_COMPANION_UPDATE_URL`, built like the existing `MUMCORD_UPDATE_URL`: when set, the release lists are read from `<url>/mumbot/releases` and `<url>/mumpeer/releases` instead of GitHub, and only addresses on the local machine are accepted. This makes every acceptance criterion testable without internet and without waiting for real releases. The release-notes link is not changed by the hook.
- Nothing here runs on the audio thread.

## 9. Non-functional requirements

- **Privacy**: no new outbound request without the user's existing consent. GitHub learns what it learns from the app's own check — an IP address and the Mumcord version — plus the fact that this device asked about a companion. It learns nothing about which server, which user or which running version. Only admins of servers with companions cause the request at all. Logs contain no server names, addresses, user names or certificates.
- **Security**: TLS and certificate verification as everywhere. Version texts from the server and all fields from GitHub are untrusted: length-limited, validated, shown as plain text, never interpreted as markup or as an address. The only addresses opened are built by Mumcord from fixed repository addresses.
- **Robustness**: every failure path ends in "show nothing"; the feature can never block connecting, the server info or the app's own update check.
- **Performance**: at most two small requests per day; evaluation is a few comparisons per connection.
- **Platforms**: all desktop platforms, no platform-specific behaviour.
- **Accessibility and theming**: as in section 5.5.

## 10. Build, packaging & release

No new dependencies (version parsing and HTTP are already in the app), no packaging or signing changes. Ships in milestone 0.11.0; changelog entry under "Added" in `[Unreleased]`. One documentation change outside this repository is recommended but not required: the release instructions of Mumbot and Mumpeer mention the `[security]` marker (Q4). The feature works without it; releases without the marker are simply treated as normal updates.

## 11. Acceptance criteria (verifiable in the running client)

All flows on Linux against the local test server (`testenv/`), with the latest versions served by a local fake source through `MUMCORD_COMPANION_UPDATE_URL` (the same technique as `e2e/specs/app/updater.e2e.ts`) — no internet access. "Admin" means logged in with an account that holds Write on the root channel (for example the SuperUser of the local test server); "regular user" means an account without it. The local Mumbot of the test environment is pinned to 0.4.1 (`testenv/docker-compose.yml:83`), which reports its version and is therefore a ready-made outdated companion. Update-check consent is "yes" unless stated otherwise.

- **AC-18.1** Admin, fake source says Mumbot 0.6.1: after connecting, the notice "Update available for Mumbot on …" appears with "Mumbot 0.4.1 is running. 0.6.1 is available.", a "Release notes" action and "Dismiss". It does not take focus and no dialog opens.
- **AC-18.2** Same setup, server info: the "Mumbot version" row shows "0.4.1 · Update available: 0.6.1" and a "Release notes" link.
- **AC-18.3** Regular user on the same server at the same time: the "Mumbot version" row shows "0.4.1" only; no hint, no link, no notice. The fake source receives no request from this client when it is the only connected server.
- **AC-18.4** "Release notes" opens `https://github.com/Mumcord/mumbot/releases/tag/v0.6.1` through the external-link path (verified in the test by the recorded link request, without opening a browser).
- **AC-18.5** Admin clicks "Dismiss": the notice disappears; after disconnect and reconnect, and after an app restart, it does not return. The server-info hint is still shown.
- **AC-18.6** After AC-18.5, the fake source is changed to Mumbot 0.6.2 and the cache has expired (test: cache cleared or clock advanced): the notice returns once, for 0.6.2.
- **AC-18.7** Dismissal is per server: with two test servers that both have the outdated Mumbot, dismissing on one leaves the notice on the other.
- **AC-18.8** Fake source says the latest stable Mumbot is 0.4.1 and additionally lists `0.7.0-rc.1` flagged as pre-release and a draft: no notice; the row shows "0.4.1 · Up to date" for the admin.
- **AC-18.9** Fake source lists Mumbot 0.6.1 with `[security]` in its title: notice title and line use the security wording, and the row shows "Security update available: 0.6.1".
- **AC-18.10** Update-check consent "no", and separately "not asked yet": no request reaches the fake source; no notice and no hint; the version rows show plain versions.
- **AC-18.11** Fake source not reachable (stopped): no notice, no hint, no error shown; connecting and the server info work normally. After the fake source is started again and the retry time has passed (test: clock advanced), the notice appears.
- **AC-18.12** Rate limit: connect, disconnect and reconnect five times and connect a second server with the same companion within one test run: the fake source receives exactly one request per companion.
- **AC-18.13** A bot that announces itself as Mumbot without a version (scripted test bot): admin sees "Mumbot version: Unknown · Update recommended" with the link, and no notice; a regular user sees no hint.
- **AC-18.14** Relay present, announcement without `rv`: admin sees the "Unknown · Needs Mumpeer 0.3.2 and Mumbot 0.6.1 or newer" hint on the "Mumpeer version" row and no notice for Mumpeer. With an announcement that carries `rv` = 0.3.1 and a fake latest of 0.3.2: row hint and notice for Mumpeer appear as for Mumbot. (Run in the relay test setup, `e2e/helpers/relayenv.ts`.)
- **AC-18.15** A bot announces a version that is not a version number (for example `0.6.1<b>x`, or 33 characters): the app shows no markup, treats the version as unknown and stays stable.
- **AC-18.16** Rights change while connected: the admin account loses Write on the root channel (changed by a second admin client) → notice and hints disappear without reconnecting; granting it again brings them back.
- **AC-18.17** The notice and the rows are fully operable by keyboard, the notice is announced by the screen reader as a status message without moving focus, and both look correct in light and dark theme. Dark and light screenshots of the rows and the notice are committed to `docs/images/screenshots/`.
- **AC-18.18** The consent explanation in the first-run question and in Settings → Updates contains the new sentence about Mumbot and Mumpeer.
- **AC-18.19** A server without any companion (plain test server without Mumbot): nothing new is visible for admins or regular users, and no request reaches the fake source.

## 12. Decision log

| Topic | Decision | Reason in one line |
|---|---|---|
| Who is an admin | Write permission on the root channel | Already known to Mumcord; covers SuperUser and the default admin group |
| Source of the latest version | GitHub releases of Mumcord/mumbot and Mumcord/mumpeer | Same source and code as the app's own check; nothing new to host |
| Does Mumbot need a new release | No | Mumbot has sent its version since 0.4.0; Mumpeer's version needs Mumpeer 0.3.2 + Mumbot 0.6.1, which exist |
| Consent | Reuse "Check for new versions"; add one explaining sentence; no new switch | No new request without consent, no extra question for the user |
| What "outdated" means | A higher stable release exists; drafts and pre-releases ignored | Admins should not be pushed onto test versions |
| Unknown version | No notice; a quiet row hint for admins only | A hint is useful, a pop-up based on a guess is not |
| Where it appears | Server info rows (permanent) plus one quiet notice (nudge) | The row is the place to look it up; the notice makes sure it is noticed once |
| Version rows for everyone | Yes, plain version; "update available" for admins only | The Mumpeer row is already public; the hint is only useful to people who can act |
| Dismissal | Per server, per companion, per version, stored locally | No nagging, but a new release is announced again |
| Security updates | `[security]` marker in the release title or notes → stronger wording, still dismissible | Simple, optional convention; Mumcord informs and does not force |
| Link target | Release page of the latest version, address built by Mumcord, opened via `open_link` | No address from outside is ever opened |
| Update checks off / offline | Silent: nothing shown, nothing reported | An optional hint must never become an error message |
| Rate limits | Once per companion per 24 h, retry after 1 h on failure, stale cache up to 7 days | At most two requests a day |
| Tests | `MUMCORD_COMPANION_UPDATE_URL` pointing at a local fake source | Fully testable offline, same technique as the app update test |
| Auto-update of companions | Never | Mumcord is a client; it does not operate servers |

## 13. Open points & risks

Open questions. Each has a recommended default; building starts on the defaults and only changes if the answer differs.

- **Q1 — Is "Write on the root channel" the right admin rule?** Default: **yes**. Alternative: any admin right at the root channel (kick, ban, …), which would also tell moderators who usually cannot update anything.
- **Q2 — May every user see the plain "Mumbot version" row?** Default: **yes**, like "Mumpeer version" today; only the update hint is admin-only. Alternative: hide both version rows from non-admins (changes existing behaviour).
- **Q3 — Unknown version: hint or silence?** Default: **quiet row hint for admins, no notice**. Alternative: say nothing at all.
- **Q4 — Security marker `[security]` in release title or notes.** Default: **build it**, and mention the marker in the release instructions of both companion repositories. Alternative: drop FR-18.19–18.21 for now and treat all updates alike.
- **Q5 — A separate switch "Tell me about Mumbot and Mumpeer updates"?** Default: **no**; "Dismiss" per version is enough, and turning update checks off turns this off too.
- **Q6 — Also write an activity-log entry?** Default: **no**; the notice and the row are enough, and the log stays about what happened on the server.
- **Q7 — Existing users who already said "yes" to update checks: ask again because of the added sentence?** Default: **no**; same purpose, same recipient (GitHub), visible in the settings.
- **Q8 — How long is a dismissed notice gone?** Default: **until a newer version is released**. Alternative: remind again after 30 days for the same version.
- **Q9 — Several Mumbots with different versions on one server.** Default: **use the oldest for the notice, show the range in the row**.

Risks and notes:

- The rule in FR-18.1 relies on the product name "Mumbot". Bots older than 0.5.0 do not send a product name; Mumcord then derives it from the bot's name, which is "mumbot" by default (`crates/engine/src/mumcord.rs:206`). A renamed bot older than 0.5.0 is not recognised and simply gets no notice — acceptable.
- The local test environment pins Mumbot in two places with different versions (`testenv/docker-compose.yml:83` → 0.4.1, `scripts/mumbot.env:6` → 0.6.0), although `testenv/README.md:94` says they move together. The acceptance tests must not depend on a specific pinned number: they read the running version from the app and let the fake source offer something higher or equal as needed.
- Mumpeer is pinned by commit, not by version, in the test setup (`.github/workflows/e2e.yml`). Whether that commit already reports `rv` decides if AC-18.14's second half runs against the real relay or against a scripted announcement; both are acceptable.
- GitHub may change or limit its anonymous API. The effect is the same as being offline: silence. The app's own update check carries the same risk.
- The exact position of the notice among the existing notices follows the existing pattern; if the issue gets a mockup, the mockup wins.

## 14. Impact on the roadmap

None on epics. Standalone feature in milestone 0.11.0, listed in the spec index of `specs/roadmap.md`. It makes later companion features easier to roll out, because admins learn about new Mumbot and Mumpeer releases without leaving Mumcord.
