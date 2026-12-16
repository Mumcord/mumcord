#!/usr/bin/env python3
"""Synthesizes the Mumcord notification sounds (48 kHz mono 16-bit WAV). CC0.

Run: python3 generate.py   (writes the .wav files next to this script)
"""
import math, struct, wave, os

RATE = 48000
PEAK = 0.12  # about -18 dBFS: subtle by design


def tone(freq, dur, attack=0.006, decay=0.035):
    n = int(RATE * dur)
    out = []
    for i in range(n):
        t = i / RATE
        env = min(1.0, t / attack) * math.exp(-t / decay)
        # slight second harmonic for a soft, round timbre
        s = math.sin(2 * math.pi * freq * t) + 0.25 * math.sin(4 * math.pi * freq * t)
        out.append(s * env)
    # short fade-out so the end is click-free
    fade = int(RATE * 0.008)
    for i in range(fade):
        out[n - 1 - i] *= i / fade
    return out


def seq(parts):
    """parts: list of (freq, dur, start_offset_s)."""
    total = max(o + d for _, d, o in parts)
    buf = [0.0] * int(RATE * total)
    for f, d, o in parts:
        for i, v in enumerate(tone(f, d)):
            buf[int(RATE * o) + i] += v
    m = max(abs(v) for v in buf)
    return [v / m * PEAK for v in buf]


SOUNDS = {
    "user_joined": [(659.3, 0.11, 0.0), (880.0, 0.15, 0.08)],
    "user_left": [(880.0, 0.11, 0.0), (659.3, 0.15, 0.08)],
    "mute": [(523.3, 0.12, 0.0), (392.0, 0.16, 0.07)],
    "unmute": [(392.0, 0.12, 0.0), (523.3, 0.16, 0.07)],
    "deafen": [(440.0, 0.11, 0.0), (330.0, 0.11, 0.07), (247.0, 0.15, 0.14)],
    "undeafen": [(247.0, 0.11, 0.0), (330.0, 0.11, 0.07), (440.0, 0.15, 0.14)],
    "message": [(1046.5, 0.18, 0.0)],
    # you are mentioned: two quick high notes, clearly different from the single message tone
    "mention": [(1318.5, 0.09, 0.0), (1760.0, 0.20, 0.09)],
    # you join a channel for voice: rising major arpeggio, brighter than user_joined
    "voice_join": [(523.3, 0.10, 0.0), (659.3, 0.10, 0.07), (784.0, 0.17, 0.14)],
    # you disconnect: a low falling fifth, like putting down a phone
    "hang_up": [(523.3, 0.12, 0.0), (349.2, 0.20, 0.10)],
    # you quit while in voice: a slow falling arpeggio down to the low C, a longer goodbye than
    # hang_up
    "quit": [(784.0, 0.10, 0.0), (659.3, 0.10, 0.09), (523.3, 0.10, 0.18), (392.0, 0.22, 0.27)],
    # you switch to another channel: a quick up-down-up step, neither arriving nor leaving
    "channel_switch": [(587.3, 0.08, 0.0), (784.0, 0.08, 0.06), (587.3, 0.08, 0.12), (784.0, 0.14, 0.18)],
    # Activity sounds (#1116). Every event has its own cue; arrivals and starts rise, departures
    # and stops fall, and each pair mirrors itself so the family stays recognisable.
    # someone starts a watch party: a four-note rising G major run, festive but short
    "party_started": [(392.0, 0.08, 0.0), (493.9, 0.08, 0.06), (587.3, 0.08, 0.12), (784.0, 0.17, 0.18)],
    # someone joins / leaves the watch party: a rising / falling fifth, wider than user_joined
    "party_joined": [(523.3, 0.11, 0.0), (784.0, 0.15, 0.08)],
    "party_left": [(784.0, 0.11, 0.0), (523.3, 0.15, 0.08)],
    # someone starts / stops a screen share: an A major triad up, and its outer notes down
    "share_started": [(440.0, 0.10, 0.0), (554.4, 0.10, 0.07), (659.3, 0.17, 0.14)],
    "share_stopped": [(659.3, 0.12, 0.0), (440.0, 0.20, 0.10)],
    # someone starts / stops watching your screen: a high, light rising / falling fourth
    "viewer_started": [(784.0, 0.08, 0.0), (1046.5, 0.13, 0.06)],
    "viewer_stopped": [(1046.5, 0.08, 0.0), (784.0, 0.13, 0.06)],
    # someone turns their camera on / off: a quick high blip, then a step up / down
    "camera_started": [(1174.7, 0.05, 0.0), (880.0, 0.08, 0.06), (1174.7, 0.14, 0.12)],
    "camera_stopped": [(880.0, 0.05, 0.0), (1174.7, 0.08, 0.06), (880.0, 0.14, 0.12)],
    # you start / stop your own camera: a repeated note, then up / down, like mute and unmute
    "own_camera_started": [(698.5, 0.07, 0.0), (698.5, 0.07, 0.08), (932.3, 0.14, 0.16)],
    "own_camera_stopped": [(932.3, 0.07, 0.0), (932.3, 0.07, 0.08), (698.5, 0.14, 0.16)],
    # someone connects to / leaves the server: low and soft, below the channel joins
    "server_joined": [(329.6, 0.11, 0.0), (440.0, 0.15, 0.08)],
    "server_left": [(440.0, 0.11, 0.0), (329.6, 0.15, 0.08)],
    # someone starts a plugin activity: a quick high C major run
    "plugin_activity": [(1046.5, 0.07, 0.0), (1318.5, 0.07, 0.05), (1568.0, 0.15, 0.10)],
    # a plugin pushed an event: one note, a fourth above the message tone
    "plugin_event": [(1396.9, 0.16, 0.0)],
}

here = os.path.dirname(os.path.abspath(__file__))
for name, parts in SOUNDS.items():
    with wave.open(os.path.join(here, name + ".wav"), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<h", round(v * 32767)) for v in seq(parts)))
