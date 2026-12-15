# Mumcord · Feature 20 – Keep other applications' sound out of the microphone · Specification

> Status: Ready to build on the recommended defaults (open questions with defaults in section 13) · As of: 2026-12-05
> Sources: issue #900 ("Keep other applications' sound out of the microphone"), product owner decision of 2026-12-02 (whole feature in milestone 0.11.0, on every platform where it is technically possible), issue #978 (phases C and D, Windows and macOS, moved to 0.12.0), product owner decision of 2026-12-05 (all 0.12.0 work goes directly to `main`)
> Builds on: `specs/01-foundation-specification.md` (stack, audio pipeline, settings storage, locales, accessibility), `specs/03-comfort-polish-specification.md` (settings conventions), `specs/07-file-sharing-screenshare-specification.md` (screen-share sound and its "not available" states), `specs/13-freebsd-support-specification.md` (FreeBSD audio). All decisions there stay valid.
> Numbering: file number 20 → requirement IDs `FR-20.x` and `AC-20.x`. Standalone feature of milestone 0.11.0, not a roadmap epic. Base branch: `milestone/0.11.0` for phases A and B; phases C and D (issue #978, milestone 0.12.0) go to `main`.

## 1. Goal & context

When you use speakers, your microphone hears everything the speakers play. Mumcord already removes one part of that: the voices of the other people, so they do not hear themselves. It does not remove music, a video or a game running in another application, so everyone in the channel hears it.

The reason is simple. An echo canceller can only subtract sound it has a copy of. Today that copy (the "reference") is only what Mumcord itself plays:

- The playback thread hands every frame it is about to play to a hook (`crates/codec/src/mixer/playback.rs:71-79`, called at `:456-459`).
- The voice pipeline puts those frames into a lock-free queue (`crates/engine/src/voice.rs:447-452`, queue in `crates/codec/src/dsp/echo_ref.rs`).
- The send path takes them out before each microphone frame and gives them to the echo canceller of the `sonora` library (`crates/codec/src/dsp/mod.rs:149-156` and `:224-249`).
- The setting `echo_cancellation` switches the canceller and is on by default (`crates/store/src/settings.rs:718`, `:1120`).

Sound from any other application never reaches that queue. There is also no way for a user to point Mumcord at the computer's sound output by hand, because those "monitor" sources are deliberately left out of the microphone list (`crates/audio/src/io/sound_server.rs:158`).

**This feature gives the echo canceller a copy of everything the computer plays on the output device Mumcord uses**, so that music, videos and games are subtracted from the microphone signal the same way the other people's voices are today. The official Mumble client offers the same idea on some systems, so this is a known and proven approach.

Two corrections to the issue text, found while checking the code:

- The issue says FreeBSD turns echo cancellation off by default to save CPU. That was only an option considered in the FreeBSD brainstorming and was **not** chosen (`specs/13-freebsd-support-brainstorming.md:246-250`, FR-13.18 in `specs/13-freebsd-support-specification.md:88`). Echo cancellation is on by default on every desktop platform. The CPU concern is still valid and is handled in section 9.
- Sound played by Mumcord's own window (audio attachments in chat, link previews) does not pass through the playback thread and is therefore also missing from today's reference. The new reference covers it as a side effect.

## 2. Scope

### 2.1 In scope (milestone 0.11.0)

- A second reference for the echo canceller: the complete sound of the output device Mumcord plays to ("system sound"), captured locally.
- One new setting, a switch directly below the existing echo cancellation switch, **off by default** (section 5, decision D7).
- Linux with PipeWire, Windows 10 and 11, and macOS 14.2 or newer. macOS starts with a short feasibility check with a clear go/no-go rule (section 12, phase D).
- A clear "not available" state with a reason and a headphones hint everywhere else: Linux without PipeWire, macOS older than 14.2, FreeBSD.
- Automatic, silent fallback to today's behaviour whenever the capture is missing or breaks.
- An offline test that proves the cancelling with a known signal and no real devices, plus Linux end-to-end tests; manual checklists for Windows and macOS.
- Translations for all shipped locales, documentation (README, `PRIVACY.md`), changelog entry.

### 2.2 Out of scope / later

- "Voice isolation" (keeping only speech-like sound): not part of this feature, see decision D10.
- Detecting headphones automatically (decision D8).
- Cancelling sound that plays on a *different* output device than the one Mumcord uses (decision D2).
- Virtual sound devices on macOS (BlackHole and similar), macOS older than 14.2, Linux with PulseAudio only or plain ALSA, FreeBSD.
- Android and iOS: there the system does the echo cancelling, not Mumcord (`crates/engine/src/session/types.rs:90-98`), and it already covers all sound of the device.
- Turning the option on by default (revisited after 0.11.0, question Q1).
- Any change to low-latency mode, noise suppression, automatic volume, or to how screen-share sound is captured.

## 3. Roles & permissions

Purely local; no Mumble permissions or server roles are involved, and the server sees no difference.

| Role | Action | Enforced by |
|---|---|---|
| Any user | Turn "Also remove other apps' sound" on or off | Client only |
| Operating system | Allow or deny the capture of system sound (macOS only: "System Audio Recording Only" permission) | macOS privacy settings |

## 4. Functional requirements

**Setting and activation**

- **FR-20.1** A new boolean app setting `system_echo_reference` (UI name `systemEchoReference`) exists, defaults to `false`, and persists like the other voice settings.
- **FR-20.2** The system reference is used only when all of these are true: the setting is on, `echo_cancellation` is on, low-latency mode is off (it bypasses the canceller, `crates/codec/src/dsp/mod.rs:219-222`), the engine cancels echo itself (`EchoCancellationMode::Engine`), and the platform supports the capture. In every other case behaviour is exactly as today.
- **FR-20.3** Changing the setting takes effect within two seconds, without reconnecting and without interrupting voice.
- **FR-20.4** The capture runs only while the voice pipeline runs (connected to a server). No system sound is captured while Mumcord is disconnected, and none during the microphone test unless the pipeline is running.

**Reference source**

- **FR-20.5** The system reference is the complete mix of the output device Mumcord plays to, *including* Mumcord's own playback. While it is in use it **replaces** today's reference; the two are never added together. This rules out counting Mumcord's own sound twice (decision D1).
- **FR-20.6** The tapped device is always the one Mumcord's playback currently uses. If that is "system default", the capture follows the system default. When Mumcord's output device changes (user choice, hot-plug, default changed), the capture reopens on the new device without user action.
- **FR-20.7** The captured sound is converted to the pipeline's format (48 kHz mono, 10 ms frames) outside the real-time path. Where the operating system can deliver that format itself it does the conversion; otherwise the existing converter based on `rubato` (`crates/audio/src/io/resample.rs`) is used.

**Hand-over to the canceller (real-time rules)**

- **FR-20.8** The capture hands frames to the send path through its own lock-free single-producer/single-consumer ring with a fixed capacity of 20 frames (200 ms), the same type and size as today's reference queue (`crates/codec/src/dsp/echo_ref.rs:17-33`). The ring is allocated once when the pipeline starts.
- **FR-20.9** Drop policy: when the ring is full, the new frame is dropped and a counter is increased; nothing waits. A dropped frame only weakens cancelling for a moment. This is the policy the existing queue already has (`echo_ref.rs:43-58`).
- **FR-20.10** Neither the capture callback nor the send path allocates, locks, logs or does I/O for this feature. Problems are counted in atomic counters and reported later from a non-real-time thread. The existing allocation test of the send chain (`crates/codec/src/dsp/tests.rs`, "must not allocate") is extended to the new path.
- **FR-20.11** The send path drains **both** rings before every microphone frame, as it drains the single one today, and feeds the canceller from exactly one of them:
  - from the system ring while it delivers;
  - from Mumcord's own ring when the system ring has delivered nothing for 20 microphone frames in a row (200 ms);
  - back from the system ring after it has delivered for 100 frames in a row (1 s).
  The decision is made inside the send path from counters only, so it is deterministic and testable offline.
- **FR-20.12** Mumcord's own reference keeps running unchanged at all times, so the fallback of FR-20.11 is always available and losing the capture can never make things worse than today.

**Availability and failure**

- **FR-20.13** The engine reports one status to the UI: `off`, `active`, `fallback` (wanted but the capture is not delivering; today's behaviour applies), `permission_needed` (macOS), or `unavailable` with a reason code (`no_pipewire`, `os_too_old`, `unsupported_platform`, `low_latency`, `echo_cancellation_off`).
- **FR-20.14** If the capture cannot be opened or breaks, Mumcord falls back silently (FR-20.11), writes **one** log line with a reason code, sets the status to `fallback`, and retries: immediately when the output device changes, otherwise every 30 seconds. No dialog, toast or sound. A recovery is logged once as well.
- **FR-20.15** The stored setting is never changed by Mumcord. A user who turned the option on keeps it on through failures, permission denials and platform changes.
- **FR-20.16** On macOS the permission prompt appears only as a direct result of the user turning the switch on, never at app start or on connect. If the permission is missing, the status is `permission_needed` and behaviour is as today.

**Privacy**

- **FR-20.17** Captured system sound exists only in memory as the canceller's reference. It is never encoded, sent, written to disk, passed to plugins, shown in level meters, or logged. Logs for this feature contain reason codes and counters only, never device names, application names or audio.

**Windows and macOS (phases C and D, issue #978)**

- **FR-20.18** On Windows and macOS the capture runs at the format the output device plays (a loopback cannot ask for another); the device callback only mixes down to mono into a lock-free ring, and the capture's own thread converts to 48 kHz with the existing `rubato` converter and cuts 10 ms frames (FR-20.7, FR-20.10).
- **FR-20.19** Following the device (FR-20.6) on Windows and macOS: while Mumcord plays to "system default", the capture compares the system default output device with the tapped one twice a second and reopens on the new one. A stream that breaks (device unplugged) is reopened at once. At most 5 reopens within 10 seconds; past that the capture counts as failed and FR-20.14 applies (status `fallback`, retry every 30 seconds).
- **FR-20.20** macOS permission (section 6.3, FR-20.16): the macOS capture hands no frame to its ring until the first frame that carries sound (above -80 dBFS). A tap that is not allowed delivers pure silence, so it never replaces Mumcord's own reference and the other people's voices stay cancelled as today. When the capture runs but has heard only silence while Mumcord's own playback carried sound for 3 seconds (300 frames) since it was opened, the status is `permission_needed`, one log line with the reason code `permission_needed` is written, and the capture is reopened every 30 seconds until it hears sound; then the status is `active`. While nothing plays at all, nothing can be told and the status stays as when starting.
- **FR-20.21** macOS: the permission prompt is triggered right after "Continue" in Mumcord's explanation (section 5) by opening a short tap on the default output device (1 second); the explanation is shown only the first time the switch is turned on on that computer. The status line "macOS has not allowed this yet." has the button "Open System Settings", which opens Privacy & Security → Screen & System Audio Recording.
- **FR-20.22** macOS: an output device that also has inputs of its own (some USB headsets appear as one device) is never tapped, because opening it for capture would record its microphone instead of what it plays. The capture fails with the reason code `device_records` and FR-20.14 applies.

## 5. UI & UX

Location: **Settings → Voice**, group "Processing", directly below the "Echo cancellation" switch (`ui/src/features/settings/sections/VoiceSection.tsx:218-225`), visually indented as its sub-option. It does **not** replace the echo cancellation switch: echo cancellation stays the main switch, the new one extends what it removes.

```text
┌────────────────────────────────────────────────────────────────────┐
│ Processing                                                         │
│                                                                    │
│  [x] Echo cancellation                                             │
│      Stops others from hearing themselves when you use speakers.   │
│                                                                    │
│      [ ] Also remove other apps' sound                            │
│          Keeps music, videos and games that play through your      │
│          speakers out of your microphone. Mumcord listens to       │
│          your computer's sound only to subtract it. It is never    │
│          sent, recorded or stored. Not needed with headphones.     │
│          ● Active                                                  │
│                                                                    │
│  [x] Automatic volume                                              │
└────────────────────────────────────────────────────────────────────┘
```

States of the switch (the row is always shown on desktop, never hidden, so users on every platform learn why it is missing and what to do instead — the same pattern as the screen-share "Sound" switch, AC-7.66):

| Situation | Switch | Line below the hint |
|---|---|---|
| Available, off | Enabled, off | — |
| On and working | Enabled, on | "Active" |
| On, not connected to a server | Enabled, on | "Starts when you connect" |
| On, capture failed | Enabled, on | "Not working right now. Only Mumcord's own sound is removed. Mumcord keeps trying." |
| macOS, permission missing | Enabled, on | "macOS has not allowed this yet." plus a button "Open System Settings" |
| Echo cancellation off | Disabled, keeps its stored value | "Needs echo cancellation." |
| Low-latency mode on | Disabled, keeps its stored value | "Not available in low-latency mode." |
| Linux without PipeWire | Disabled | "Needs PipeWire. With headphones you do not need this." |
| macOS older than 14.2 | Disabled | "Needs macOS 14.2 or newer. With headphones you do not need this." |
| FreeBSD | Disabled | "Not available on FreeBSD. With headphones you do not need this." |
| Phone apps / system echo cancelling | Row hidden | — (the system already does it) |

Further rules:

- The option shipped with a "Beta" badge, shared with the "Advanced (AI)" noise suppression choice. Both left Beta in 0.14.0 (#1069), and the shared `voice.noiseChoiceBeta` text was removed.
- macOS only, first time the switch is turned on: before the system prompt, a short in-app explanation ("macOS will now ask whether Mumcord may record system audio. Mumcord uses it only to remove that sound from your microphone.") with "Continue" and "Cancel". Cancel leaves the switch off.
- Settings search finds the row via "echo", "music", "speakers", "other apps", "system sound", "loopback" (entries in `ui/src/features/settings/settingsIndex.ts`, next to the existing echo cancellation entry at `:186-187`).
- No hotkey, tray or overlay changes. No toast when the state changes; the status line is the only place.
- Accessibility: existing switch component; keyboard operable; the screen-reader label is the switch label; hint and status line are linked via `aria-describedby`; the status line is a polite live region so a change is announced once; the disabled reason is read out (not only shown as a tooltip); state is never conveyed by colour alone.
- Design: light and dark theme, system scaling. Screenshots (dark and light) of the states "off", "active" and one "disabled with reason" go to `docs/images/screenshots/` and into the pull request.
- All new strings are translated into every shipped locale (27 on the milestone branch at the time of writing, `ui/src/locales/`) through the normal process; terms follow `ui/src/locales/GLOSSARY.md`.

## 6. Audio & network

### 6.1 What changes in the pipeline

```mermaid
flowchart LR
    P[Mumcord playback thread] -->|own reference, as today| R1[(ring 1)]
    P --> O[Output device]
    A[Other applications] --> O
    O -->|system capture: everything the device plays| C[Capture + conversion to 48 kHz mono]
    C --> R2[(ring 2)]
    M[Microphone] --> S[Send path]
    R1 --> S
    R2 --> S
    S -->|uses ring 2 while it delivers, else ring 1| E[Echo canceller]
    E --> N[Noise suppression, gain, Opus, network]
```

Nothing after the echo canceller changes. No protocol message is added or changed; the feature works against any unmodified standard Mumble server and needs nothing on the server side.

### 6.2 Timing between the two devices

- **Order.** The canceller can only subtract sound whose copy arrives *before* the echo does. The system capture sees the sound at about the moment the device plays it; the echo then still has to travel through the air and through the microphone's own buffering, which takes longer. So the copy normally arrives first. This must be confirmed by measurement on each platform (phases B to D). The offline test of phase A defines the supported window: the cancelling target must be met when the reference leads the echo by anything from 0 to 150 ms.
- **Delay.** The canceller finds the delay between reference and echo on its own and adapts when it changes; Mumcord does not estimate it. After a jump (device change, switch between the two rings) it needs up to about two seconds to settle; during that time some sound can leak, as it would today after a device change.
- **Different clocks.** Microphone and output device run on separate clocks that drift apart slowly. This is already the case today between Mumcord's playback and the microphone, and the existing rule handles it: before each microphone frame the send path takes *everything* that is waiting (`crates/codec/src/dsp/mod.rs:224-235`), so the ring never fills up slowly; drift shows up as an occasional frame more or less, which the canceller tolerates. The system capture reads from the same device Mumcord plays to, so it adds no third clock.
- **Sample rate.** If the device does not run at 48 kHz, the conversion happens before the ring (FR-20.7), never in a real-time callback.
- **When alignment is lost** (capture stalls, frames dropped in bursts, device removed): the rule of FR-20.11 moves the canceller back to Mumcord's own reference within 200 ms and returns after one second of steady delivery. The user hears at worst what they hear today.
- **Silence.** Some systems deliver no captured frames while the device is completely silent. That looks like a stall and triggers the same fallback, which is harmless: with nothing playing there is nothing to remove. During a call Mumcord's own playback stream keeps the device running, so the capture keeps flowing.

### 6.3 Per platform

| Platform | Approach | Minimum | Permission / indicator | Verdict |
|---|---|---|---|---|
| **Linux** | A PipeWire capture stream on the output device ("sink") Mumcord plays to, reading what the device plays. Asked for at 48 kHz mono, so PipeWire converts. | PipeWire running (any distribution Mumcord supports today) | No prompt. Sound mixers list a recording stream named "Mumcord echo reference". | **In 0.11.0**, verified automatically |
| Linux, PulseAudio only / plain ALSA | — | — | — | Not available, reason shown ("Needs PipeWire") |
| **Windows** | WASAPI loopback of the output device Mumcord plays to (the classic device loopback, not the per-application variant used for screen sharing), opened through `cpal`. Mumcord converts the format (FR-20.18). | Windows 10, every version Mumcord supports | No prompt, no indicator. | **In 0.12.0** (issue #978), manual checks |
| **macOS** | A Core Audio "tap" of all processes on the output device Mumcord plays to (system API since macOS 14.2), opened through `cpal`'s loopback, which wraps the tap in a private aggregate device. | macOS 14.2 | One system prompt "record system audio" (permission "System Audio Recording Only"); needs the text key `NSAudioCaptureUsageDescription` in the app bundle. macOS shows its own recording indicator while it runs. | **In 0.12.0** (issue #978); the phase D check on a real Mac and checklist 11.4 are still open |
| macOS 13 to 14.1 | — | — | — | Not available, reason shown |
| **FreeBSD** | The OSS sound system has no standard way to read back what a device plays without the user reconfiguring the system as administrator. | — | — | Not available, reason shown |

Why these choices:

- **Linux: PipeWire only.** Screen-share sound already requires PipeWire and has the "needs PipeWire" state and tests. Supporting PulseAudio-only systems would need a second capture implementation for a shrinking group of systems (question Q3).
- **Windows: device loopback instead of the screen-share capture.** The existing screen-share capture (`crates/engine/src/screen_share/sound/windows.rs`) deliberately *excludes* Mumcord's own sound and needs Windows 10 version 2004. The echo reference wants the opposite, the full device mix (FR-20.5), which the older and simpler device loopback delivers on every supported Windows version.
- **macOS: taps instead of the alternatives.** Evaluated honestly:
  - *Core Audio taps (14.2+), recommended.* Sound only, a narrow permission ("System Audio Recording Only"), can tap one specific output device, no extra software. Downsides: new API with little field experience, macOS-only code the team cannot test automatically, and macOS gives no clean way to ask whether the permission was granted — a denied tap just delivers silence. Mumcord therefore treats "the capture delivers pure silence while Mumcord itself is playing" as `permission_needed`.
  - *ScreenCaptureKit (macOS 13+), rejected.* Mumcord already uses it for screen-share sound (`crates/engine/src/screen_share/sound/macos.rs`), but it needs the broader "Screen & System Audio Recording" permission, macOS shows the screen-recording indicator and asks the user to re-confirm regularly on macOS 15, and it cannot be tied to one output device. Asking for screen recording to improve a microphone is the wrong trade for the user's trust.
  - *Virtual devices (BlackHole and similar), rejected.* The user would have to install a third-party driver and re-route their sound output by hand. Mumcord must work without anything extra installed.
  - *Not supporting macOS at all* is the fallback if the phase D check fails (section 12).

### 6.4 What is reused from screen-share sound

Mumcord already captures application sound for screen sharing on Linux, Windows and macOS (`crates/engine/src/screen_share/sound/`); on FreeBSD screen-share sound does not exist (`README.md:176`). That code solves a different problem — it selects *some* applications and always *excludes* Mumcord — so it is not reused as a whole. Reused are its proven building blocks:

- Linux: the pattern of a PipeWire loop on its own thread whose callback only cuts samples into 10 ms frames on a lock-free queue (`sound/linux.rs:15-16`), and the check whether PipeWire is running (`linux::running`, used at `sound/mod.rs:53-55`).
- Windows: reacting to output device changes and the reopen-with-limits rule (`sound/windows.rs:6-10`, `windows_rules.rs` `Reopen`), and the stereo-to-mono framing (`MonoFrames`).
- macOS: the "push any sample count, emit 10 ms frames, never block, count drops" sender (`sound/macos.rs:19-60`) and the OS version check (`capture_macos.rs:59-61`, `:163-166`).
- Everywhere: the availability reasons `NoPipeWire` and `OsTooOld` as a model for FR-20.13 (`sound/status.rs:39-52`), and the wording pattern "No sound: needs PipeWire".

## 7. Data & state model

| Entity | Field | Type | Required | Rules/notes |
|---|---|---|---|---|
| App settings | `system_echo_reference` | boolean | yes | Default `false`; stored and exposed like `echo_cancellation` (`crates/store/src/settings.rs`, `src-tauri/src/commands/settings.rs:737`) |
| Engine status (not stored) | `systemEchoReference` | `off` · `active` · `fallback` · `permission_needed` · `unavailable(reason)` | yes | FR-20.13; sent to the UI on change |
| Engine counters (not stored) | frames delivered, frames dropped, switches to fallback | integers | yes | Atomic; for the one log line and for tests |

```mermaid
stateDiagram-v2
    [*] --> off
    off --> unavailable: platform / mode cannot do it
    off --> active: switch on, capture delivers
    off --> permission_needed: macOS, not allowed
    active --> fallback: no frames for 200 ms or capture error
    fallback --> active: frames for 1 s
    permission_needed --> active: permission granted
    active --> off: switch off
    fallback --> off: switch off
```

No new tables and no schema migration beyond the settings key.

## 8. Technology & architecture

- **Where the code lives.** The capture is device I/O and belongs to the `audio` crate (`crates/audio/src/io/`), next to the existing device streams, with one small platform part each for Linux, Windows and macOS. The second ring and the selection rule (FR-20.11) belong to the DSP chain in `codec` (`crates/codec/src/dsp/`). The `engine` only wires them together where it already creates the first ring (`crates/engine/src/voice.rs:447-452`) and publishes the status. `store` and `src-tauri` get the settings key; the UI gets one switch row. The UI never talks to devices.
- **Why a second ring instead of mixing into the first.** Mumcord's own reference is taken *before* the sound is played; the system capture sees it *when* it is played. Added together, the same sound would appear twice at different times and confuse the canceller. Two rings with "use exactly one" keep each reference clean and make the fallback a simple switch.
- **Why replace instead of "system sound without Mumcord, plus Mumcord's own".** That variant needs per-application exclusion on every platform and still has the two-different-times problem. The full device mix is simpler, is what actually leaves the speakers, and also covers sound from Mumcord's own window.
- **Libraries.** No new third-party service. Linux uses the PipeWire library Mumcord already links; Windows and macOS both use `cpal`'s loopback (an input stream on an output device): WASAPI device loopback on Windows, a Core Audio process tap on macOS. No new bindings crate is added; the audio crate only gains `objc2-foundation` (already in the workspace) for the macOS version check. The echo canceller (`sonora`) and its configuration stay untouched.
- **Threads.** One capture thread or OS callback per platform (producer of ring 2), the existing send thread (consumer), and the existing control thread, which opens, reopens and retries the capture and writes the log line. Nothing is added to the playback thread.
- **Test hook.** With the existing `test-backend` cargo feature, an environment variable `MUMCORD_ECHO_REFERENCE=file:<wav>` replaces the OS capture with a file played in real time, in the style of `MUMCORD_AUDIO_BACKEND` (`crates/audio/src/io/mod.rs:25-36`). It is not compiled into release builds.

## 9. Non-functional requirements

- **CPU.** The canceller already processes one reference stream and keeps processing exactly one (FR-20.11), so its own cost does not rise. New costs are the capture, the conversion and one more ring read. Budget, both measurable:
  - Automated: capture-side conversion plus hand-over take at most **200 µs per 10 ms frame at the 99th percentile** on the CI runner (2 % of one core), and the send path's time per frame rises by at most **50 µs** median with the option on.
  - Manual, per platform: in a call with music playing, Mumcord's process CPU rises by at most **one percentage point of one core** when the option is switched on.
  The existing overload protection of the send path (`crates/codec/src/dsp/mod.rs:55-66`) stays as it is.
- **Latency.** No added delay on the microphone signal and none on playback.
- **Robustness.** A missing, slow or broken capture never interrupts or delays voice (FR-20.9 to FR-20.12).
- **Privacy.** As FR-20.17. `PRIVACY.md` gets a paragraph: what is captured (the sound of the output device), when (only while connected and switched on), why (to subtract it from the microphone), and that it never leaves the device or reaches the disk. The same statement is in the switch's hint text. Operating-system indicators and permissions are listed in section 6.3.
- **Security.** No new network surface. The macOS permission is requested with an honest usage text; no other permission is added.
- **Accessibility and theming.** As section 5.
- **Platforms.** As section 6.3.

## 10. Build, packaging & release

- macOS bundle: add `NSAudioCaptureUsageDescription` (English text: "Mumcord uses your computer's sound output only to remove it from your microphone signal. It is never sent or recorded."); localised where the bundle already localises permission texts. Signing and notarisation are unchanged.
- Linux packages: no new dependency (PipeWire is already an optional runtime dependency for screen-share sound).
- Windows: no change.
- README: a row or short section in the platform table next to screen-share sound saying where the option is available. Changelog entry under "Added" in `[Unreleased]`.
- Third-party notices and SBOM are regenerated if phase D adds a bindings crate.

## 11. Acceptance criteria

### 11.1 Automated — offline, no devices (every platform's CI)

Test signals: "music" is broadband noise plus a few tones at 0.3 of full scale; the "leak" in the microphone is that music at half level (−6 dB), delayed; "speech" is the existing speech-like test signal. Noise suppression and automatic volume are off, so only the canceller is measured. Measurements use the last second after five seconds of running, as the existing echo test does (`crates/codec/src/dsp/tests.rs:182-216`).

- **AC-20.1 (attenuation).** Music fed as system reference, microphone contains only the leak, reference leading by 20 ms: the leak in the output is at least **15 dB** quieter than in the microphone signal. The same holds for leads of 0, 80 and 150 ms.
- **AC-20.2 (as good as today's path).** The result of AC-20.1 is at most **3 dB** worse than the same signal fed through Mumcord's own reference ring.
- **AC-20.3 (your voice survives).** Microphone contains leak plus speech: the speech level in the output is reduced by at most **3 dB**, and the music is still at least **10 dB** down.
- **AC-20.4 (without the option nothing changes).** Option off, same signals: output is bit-identical to the current behaviour with an empty reference.
- **AC-20.5 (fallback rule).** System ring stops delivering: after exactly 20 frames the chain uses Mumcord's own ring; after 100 delivered frames it switches back. A leak that is present in the own ring is cancelled again (≥ 10 dB) within three seconds of the switch.
- **AC-20.6 (no double counting).** With both rings delivering the same sound at different times, the output equals the output with only the system ring delivering.
- **AC-20.7 (real-time rules).** The allocation test reports zero allocations per frame on the send path with the option on; a full ring increases the drop counter and never blocks.
- **AC-20.8 (CPU budget).** The two automated limits of section 9 hold.

Why 15 dB: today's own-reference path is guarded by a 10 dB floor (`tests.rs:215`). 10 dB is heard as roughly half as loud, 15 dB as roughly a third; from there the noise suppression that follows in real use removes more of the residue. 15 dB is therefore a floor that means "clearly works", not the expected value. The first task of phase A measures the real figure; the test threshold is then set to the measured value minus 6 dB of safety margin, and never below 15 dB. If the measurement cannot reach 15 dB, building stops and the result goes back to the product owner.

### 11.2 Automated — Linux end-to-end (container)

The E2E container already runs PipeWire with a null output `e2e-sink`, or PulseAudio only, or no sound server (`e2e/container-run.sh:55-77`, `e2e/README.md:36-37`).

- **AC-20.9 (deterministic cancelling through the whole client).** Client A runs with the file audio backend and the test hook of section 8: its microphone file is speech plus leaked music, its system reference is the music file. Client B records what it receives. With the option on, the music band in B's recording is at least **10 dB** quieter than with the option off; the speech band differs by at most 3 dB. (The target is lower than offline because the signal also passes Opus and the network.)
- **AC-20.10 (real capture works).** PipeWire variant, real devices: a test application plays a signal to `e2e-sink` (helper `e2e/helpers/pwapps.ts`); with the option on, the status becomes "Active" and the engine's "frames delivered" counter rises and carries signal; with the test application stopped and restarted, the status stays or returns to "Active".
- **AC-20.11 (device change).** PipeWire variant: the default output is moved to a second null sink while connected → status returns to "Active" on the new device within five seconds, voice is not interrupted.
- **AC-20.12 (no PipeWire).** PulseAudio-only variant: the switch is disabled with "Needs PipeWire…"; the stored value is unchanged once PipeWire is back (model: `e2e/specs/media/share-sound-nopipewire.e2e.ts`).
- **AC-20.13 (no sound server at all).** Variant `none`: the app starts and connects normally, the switch is disabled with its reason, exactly one log line is written, nothing crashes.
- **AC-20.14 (dependencies of the switch).** Echo cancellation off → the row is disabled with "Needs echo cancellation." and keeps its value; low-latency mode on → disabled with its reason; both back → the row works again.
- **AC-20.15 (settings).** The row is off by default, sits directly below "Echo cancellation", carried the Beta badge until 0.14.0 (#1069), and is found by settings search for "music" and "speakers". Keyboard only: it can be reached and toggled; the status line is announced.
- **AC-20.16 (failure is silent).** The capture is killed while connected (test hook) → status "Not working right now…", one log line with a reason code and no personal data, no dialog; voice continues; the status returns to "Active" after the capture comes back.
- **AC-20.17 (privacy).** Log files of the E2E run contain no device or application names from this feature; no file with captured sound is written.
- **AC-20.18 (screenshots).** Dark and light screenshots of "off", "active" and one "disabled with reason" state are committed to `docs/images/screenshots/`.

### 11.3 Manual checklist — Windows 10 and Windows 11

Two machines or one machine plus a second client; speakers, a real microphone, a local test server.

- [ ] **M-W1** Option off, music playing in another application: the other side hears the music (baseline).
- [ ] **M-W2** Option on: status "Active"; after about two seconds the other side hears the music clearly quieter or not at all; your voice stays clear while the music plays.
- [ ] **M-W3** The other people's voices are still not echoed back to them (today's behaviour preserved).
- [ ] **M-W4** Change the Windows default output device while music plays (Mumcord output on "default"): cancelling returns within a few seconds, voice is not interrupted.
- [ ] **M-W5** Unplug and replug a USB or Bluetooth output device: status goes to "Not working right now…" at most briefly and returns to "Active".
- [ ] **M-W6** Output device at 44.1 kHz and at 96 kHz: cancelling works at both.
- [ ] **M-W7** Mumcord output set to a specific device while other applications play on a *different* device: that sound is not removed (documented limit), nothing else breaks.
- [ ] **M-W8** Headphones: no audible difference in your voice with the option on or off.
- [ ] **M-W9** Task Manager: Mumcord's CPU rises by at most one percentage point of one core when the option is switched on during a call with music.
- [ ] **M-W10** 30 minutes in a call with music: no drift, no growing delay, no drop-outs of your voice.
- [ ] **M-W11** No Windows permission prompt and no microphone or recording indicator appears because of the option.
- [ ] **M-W12** Dark and light theme, 100 % and 150 % scaling, Narrator reads label, hint and status.

### 11.4 Manual checklist — macOS (14.2 or newer, Apple silicon and Intel if available; one older macOS)

- [ ] **M-M1** First switch-on: Mumcord's own explanation appears, then the system prompt with Mumcord's usage text; "Cancel" in Mumcord's dialog leaves the switch off and shows no system prompt.
- [ ] **M-M2** Allowed: status "Active"; music from another application is clearly reduced for the other side; your voice stays clear.
- [ ] **M-M3** Denied: status "macOS has not allowed this yet."; the button opens the right page in System Settings; after allowing there, the status becomes "Active" (note whether a restart of Mumcord is needed and document it).
- [ ] **M-M4** No prompt appears at app start or on connect, with the option on or off.
- [ ] **M-M5** Note which indicator macOS shows while the option is active and that it disappears when the option is off or Mumcord is disconnected; put the exact wording into README.
- [ ] **M-M6** Switch the output between built-in speakers, a USB or HDMI device and AirPods: cancelling follows, voice is not interrupted.
- [ ] **M-M7** The other people's voices are still not echoed back.
- [ ] **M-M8** Screen sharing with sound at the same time: both work; the screen-share viewers still do not hear Mumcord's own voices.
- [ ] **M-M9** Activity Monitor: CPU rise at most one percentage point of one core.
- [ ] **M-M10** 30 minutes in a call with music: no drift, no drop-outs.
- [ ] **M-M11** macOS 13 or 14.0/14.1: the switch is disabled with "Needs macOS 14.2 or newer…"; nothing prompts.
- [ ] **M-M12** Dark and light theme, VoiceOver reads label, hint and status.

### 11.5 FreeBSD (manual, short)

- [ ] **M-F1** The switch is disabled with "Not available on FreeBSD…"; echo cancellation itself works as before.

## 12. Phasing

Each phase is one small, separately verifiable step on a feature branch from `milestone/0.11.0`; all phases are collected into one pull request against the milestone branch.

| Phase | Content | Done when |
|---|---|---|
| **A — Reference plumbing** | Second ring, selection rule (FR-20.8 to FR-20.12), setting and status (FR-20.1, FR-20.13), test hook, offline tests. No OS capture yet, no UI. First task: measure the real attenuation and fix the test threshold. | AC-20.1 to AC-20.8 green on all CI platforms |
| **B — Linux and UI** | PipeWire capture, device following, failure handling, the settings row with all states, translations, screenshots, E2E, `PRIVACY.md`, README, changelog. | AC-20.9 to AC-20.18 green |
| **C — Windows** | WASAPI device loopback, device following, failure handling. | Windows builds and lints in CI; checklist 11.3 passed and recorded in the pull request |
| **D — macOS** | Step 1, at most two working days: a small proof on a real Mac that a tap on the output device delivers sound, that the prompt and the denied case behave as assumed, and that timing meets section 6.2. **Go** → build it, bundle key, checklist 11.4. **No-go** → macOS keeps the switch disabled with a reason ("Not available on macOS yet…"), README says so, and a follow-up issue records what blocked it. | Go: checklist 11.4 passed. No-go: the disabled state verified on a Mac and the reason documented |

The FreeBSD state (M-F1) is part of phase B, since it is only the disabled row.

## 13. Decisions and open questions

### 13.1 Decisions (answers to the issue's "To clarify" list and the related points)

| # | Question | Decision | Why, in simple terms |
|---|---|---|---|
| D1 | Reference: system sound instead of, or added to, Mumcord's own playback? | **Instead of**, while the capture delivers; Mumcord's own reference stays as the automatic fallback. Never added together. | The system sound already contains Mumcord's sound. Adding both would count it twice at two different times. |
| D2 | Which output device is tapped? | The one **Mumcord plays to** (which follows the system default unless the user picked a device). Follows device changes. | That is where the voices come out, and in the normal setup also everything else. One device, one reference, no third clock. Limit: sound on a different device is not removed (Q2). |
| D3 | Which platforms in the first step? | **Linux (PipeWire), Windows 10/11, macOS 14.2+** in 0.11.0, the last one after the phase D check. | Product owner decision; these are the platforms where the system offers the capture without extra software. |
| D4 | What happens on the others? | The row is **shown but disabled with a reason and a headphones hint** — not hidden, no warning dialog. Hidden only where the system cancels echo itself (phones). | Users see that the feature exists, why they cannot use it and what helps instead. Same pattern as the screen-share Sound switch. |
| D5 | macOS: virtual devices only, or the 14.2+ taps? | **Taps only.** No virtual devices, no ScreenCaptureKit. Older macOS: not available. | Taps need no extra software and only a narrow sound-only permission. See section 6.3. |
| D6 | Clock and delay alignment? | Same device as playback, so no new clock; drift is absorbed by the existing "take everything that waits" rule; the canceller finds the delay itself; conversion by the system or `rubato` before the ring; loss of alignment → automatic fallback within 200 ms. | Section 6.2. No new estimation logic that could go wrong. |
| D7 | Defaults: on where available, or opt-in? | **Opt-in (off by default), marked "Beta"** in 0.11.0. | It adds a second live stream to the most time-critical path, macOS needs a permission prompt that must not appear unasked, and Windows and macOS can only be checked by hand. One release of real-world use first; then decide about the default (Q1). |
| D8 | Headphones? | **No detection.** The hint says it is not needed with headphones; the user simply leaves it off. | Systems cannot tell reliably whether a device is a headphone. With headphones the option does no harm; it only costs a little CPU. |
| D9 | Setting next to the echo cancellation switch, or replacing it? | **Next to it, as an indented sub-option** that needs echo cancellation to be on. | Echo cancellation stays the one main switch people know; the new option only widens what it removes. |
| D10 | "Voice isolation" fallback for platforms without capture? | **Out of scope.** | It is a different technique with different side effects (it muffles your voice while music is loud and cannot remove music with singing). Mumcord's noise suppression choices already cover the "non-speech noise" case. It deserves its own issue and spec if still wanted. |
| D11 | CPU cost? | Budget in section 9; the canceller still processes exactly one reference. | The expensive part does not get more work; only a cheap capture is added. |
| D12 | Failure handling? | Silent fallback to today's behaviour, one log line, a status line in Settings, automatic retries. | Voice must never suffer because an optional improvement fails. |
| D13 | Privacy wording? | Stated in the hint text itself, in `PRIVACY.md` and in the macOS permission text. | "Mumcord listens to your computer's sound" needs a plain explanation exactly where the user switches it on. |

### 13.2 Open questions (building starts on the recommended default)

| # | Question | Recommended default |
|---|---|---|
| Q1 | Should the option become **on by default** later? | Stay opt-in with the Beta badge in 0.11.0. Decide for 0.12.0 after one release without related crash reports or bug reports; macOS stays opt-in permanently because of the permission prompt. |
| Q2 | Other applications play on a **different device** than Mumcord (for example Mumcord on a headset, music on speakers). Tap the system default device instead in that case? | No. Keep "the device Mumcord plays to" and document the limit. If users ask for it, add a device choice later. |
| Q3 | Linux with **PulseAudio only**: support it with a second implementation? | No. Disabled with "Needs PipeWire", as for screen-share sound. |
| Q4 | If phase D ends in **no-go**, does 0.11.0 wait for macOS? | No. 0.11.0 ships Linux and Windows; macOS shows the disabled row and gets a follow-up issue. |
| Q5 | If a platform measures that the **reference arrives after the echo** (section 6.2), may Mumcord delay the microphone signal by a fixed 10 to 20 ms while the option is on? | Not built in advance. If measurement shows the need, come back with the measured numbers; the recommended answer then is yes, for that platform only, because 20 ms more delay is not noticeable in conversation. |
| Q6 | Exact **label**: "Also remove other apps' sound" or something else? | Use the label and hint of section 5; the product owner may change the wording any time before translation starts. |
| Q7 | Should the status line also appear **outside Settings** (for example a hint in the voice bar when it fails)? | No. Settings only; the failure is not worse than today's normal behaviour. |

### 13.3 Risks

- **Real rooms are harder than test signals.** Loud music through small speakers distorts, and distortion cannot be subtracted completely. Expect "clearly quieter", not "always gone". The hint text promises to keep the sound out; the README states the limit honestly.
- **The real-time send path gets a second input.** Mitigated by FR-20.8 to FR-20.12, the allocation test and the opt-in default.
- **macOS** is the least certain part: a young API, code the team cannot test automatically, and a permission whose state cannot be queried cleanly. Mitigated by the time-boxed check with a go/no-go rule.
- **Windows and macOS quality rests on manual checklists.** They must be run and recorded for every change to the platform code, not only once.

## 14. Impact on the roadmap

Standalone feature of milestone 0.11.0; no effect on the epics. `specs/roadmap.md` gets an entry in the spec index.
