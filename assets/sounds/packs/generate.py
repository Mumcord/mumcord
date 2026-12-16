#!/usr/bin/env python3
"""Synthesizes the three bundled Mumcord sound packs (FR-1.27b, #1113). CC0.

Writes retro-arcade.mcsounds, calm.mcsounds and lo-fi.mcsounds next to this script: zip
files with a manifest.json and one 48 kHz mono 16-bit WAV per sound. Everything is computed from
scratch (stdlib only, no third-party audio) and the zips are byte-for-byte reproducible.

Run: python3 generate.py
"""
import io, json, math, os, struct, wave, zipfile, zlib

RATE = 48000
PEAK = 10 ** (-18.0 / 20)  # every sound peaks at -18 dBFS, like the built-in themes
RMS_CAP_DB = -22.0  # loudest 100 ms window; the app turns louder sounds down on install
ZIP_DATE = (1980, 1, 1, 0, 0, 0)

NAMES = [
    "user_joined", "user_left", "server_joined", "server_left", "mute", "unmute", "deafen",
    "undeafen", "message", "mention", "voice_join", "channel_switch", "hang_up", "quit",
    "party_started", "party_joined", "party_left", "share_started", "share_stopped",
    "viewer_started", "viewer_stopped", "camera_started", "camera_stopped",
    "own_camera_started", "own_camera_stopped", "plugin_activity", "plugin_event", "kicked",
    "banned",
]


def hz(midi):
    return 440.0 * 2 ** ((midi - 69) / 12)


def blep(t, dt):
    """PolyBLEP correction: removes most aliasing from the hard edges of square waves."""
    if t < dt:
        t /= dt
        return t + t - t * t - 1.0
    if t > 1.0 - dt:
        t = (t - 1.0) / dt
        return t * t + t + t + 1.0
    return 0.0


def osc(wave_kind, f0, f1, n, seed):
    """One oscillator voice of n samples, gliding exponentially from f0 to f1 Hz."""
    out = []
    phase = 0.0
    lfsr = 1 + seed  # NES-style 15-bit noise register, clocked at the "frequency"
    noise = 1.0
    for i in range(n):
        f = f0 * (f1 / f0) ** (i / n) if f1 != f0 else f0
        dt = f / RATE
        if wave_kind == "noise":
            phase += dt
            while phase >= 1.0:
                phase -= 1.0
                bit = (lfsr ^ (lfsr >> 1)) & 1
                lfsr = (lfsr >> 1) | (bit << 14)
                noise = 1.0 if lfsr & 1 else -1.0
            out.append(noise)
            continue
        if wave_kind == "tri":
            s = 4.0 * abs(phase - 0.5) - 1.0
        else:
            duty = {"sq50": 0.5, "sq25": 0.25, "sq12": 0.125}[wave_kind]
            s = (1.0 if phase < duty else -1.0) + blep(phase, dt) - blep((phase + 1.0 - duty) % 1.0, dt)
            s -= 2.0 * duty - 1.0  # narrow pulses carry a DC offset; keep the wave centred
        out.append(s)
        phase += dt
        if phase >= 1.0:
            phase -= 1.0
    return out


def mix(notes, render):
    total = max(start + dur for start, dur, _ in notes)
    buf = [0.0] * (int(RATE * total) + 1)
    for start, dur, spec in notes:
        o = int(RATE * start)
        for i, v in enumerate(render(dur, spec)):
            buf[o + i] += v
    # short fade-in and fade-out over the whole sound so it never starts or ends with a click
    fin, fout = int(RATE * 0.002), int(RATE * 0.010)
    for i in range(fin):
        buf[i] *= i / fin
    for i in range(fout):
        buf[-1 - i] *= i / fout
    m = max(abs(v) for v in buf)
    return [v / m * PEAK for v in buf]


# --- Retro Arcade: square, pulse and triangle waves, NES-style noise, short arpeggios ---------


def retro_note(dur, spec):
    wave_kind, f0, f1, decay, gain = spec
    n = int(RATE * dur)
    rel = int(RATE * 0.004)
    out = osc(wave_kind, f0, f1, n, int(f0) % 97)
    for i in range(n):
        t = i / RATE
        env = min(1.0, t / 0.002) * math.exp(-t / decay) * min(1.0, (n - i) / rel)
        out[i] *= env * gain
    return out


def arp(wave_kind, midis, step, last, decay=0.035, gain=1.0, start=0.0):
    """A chiptune arpeggio: short detached notes, the last one held a little longer.

    The gaps between the notes keep the loudest 100 ms under the cap; a square wave held
    without them would be as loud as its peak.
    """
    notes = []
    for k, m in enumerate(midis):
        dur = last if k == len(midis) - 1 else step * 0.6
        notes.append((start + k * step, dur, (wave_kind, hz(m), hz(m), decay, gain)))
    return notes


def glide(wave_kind, f0, f1, dur, decay, gain=1.0, start=0.0):
    return [(start, dur, (wave_kind, f0, f1, decay, gain))]


RETRO = {
    # someone joins / leaves your channel: C major triad up / down
    "user_joined": arp("sq25", [72, 76, 79], 0.05, 0.12),
    "user_left": arp("sq25", [79, 76, 72], 0.05, 0.12),
    # someone connects to / leaves the server: the same idea lower, on the softer triangle
    "server_joined": arp("tri", [60, 64, 67, 72], 0.05, 0.14, decay=0.08),
    "server_left": arp("tri", [72, 67, 64, 60], 0.05, 0.14, decay=0.08),
    # you mute / unmute: a thin pulse stepping a fourth down / up
    "mute": arp("sq25", [76, 71], 0.06, 0.10),
    "unmute": arp("sq25", [71, 76], 0.06, 0.10),
    # you deafen / undeafen: a three-note triangle-and-pulse walk down / up an octave
    "deafen": arp("sq50", [74, 67, 62], 0.055, 0.12, decay=0.05)
    + arp("tri", [62, 55, 50], 0.055, 0.12, decay=0.05, gain=0.6),
    "undeafen": arp("sq50", [62, 67, 74], 0.055, 0.12, decay=0.05)
    + arp("tri", [50, 55, 62], 0.055, 0.12, decay=0.05, gain=0.6),
    # new message: a short two-note pulse blip
    "message": arp("sq25", [79, 84], 0.045, 0.10, decay=0.05),
    # you are mentioned: a bright double "coin" pickup, high and repeated, clearly on top
    "mention": arp("sq25", [83, 88], 0.04, 0.07)
    + arp("sq25", [83, 88], 0.04, 0.16, decay=0.05, start=0.12),
    # you join a channel for voice: a fast power-up run over two octaves
    "voice_join": arp("sq25", [60, 64, 67, 72, 76, 79, 84], 0.03, 0.14, decay=0.05),
    # you switch channel: a quick back-and-forth, neither arriving nor leaving
    "channel_switch": arp("sq12", [72, 79, 72, 79], 0.04, 0.09, decay=0.05),
    # you disconnect: a falling pitch sweep, like a ship powering down
    "hang_up": glide("sq25", 784.0, 196.0, 0.28, 0.07),
    # you quit while in voice: a short "game over" tune that walks down to the low C
    "quit": arp("sq25", [79, 74, 71, 67], 0.11, 0.11, decay=0.07)
    + arp("tri", [48], 0.0, 0.35, decay=0.14, start=0.44)
    + arp("sq25", [60], 0.0, 0.35, decay=0.12, start=0.44, gain=0.7),
    # someone starts a watch party: a little fanfare with a triangle bass
    "party_started": arp("sq25", [67, 72, 76, 79], 0.06, 0.06, decay=0.05)
    + arp("sq25", [84], 0.0, 0.22, decay=0.1, start=0.26)
    + arp("tri", [48, 55], 0.12, 0.3, decay=0.12, gain=0.8),
    # someone joins / leaves the watch party: an octave jump up / down
    "party_joined": arp("sq25", [67, 79], 0.07, 0.13),
    "party_left": arp("sq25", [79, 67], 0.07, 0.13),
    # someone starts / stops a screen share: a triangle sweep up / down with a pulse blip on top
    "share_started": glide("tri", 300.0, 1200.0, 0.18, 0.2)
    + arp("sq12", [88], 0.0, 0.08, decay=0.04, start=0.16, gain=0.7),
    "share_stopped": arp("sq12", [88], 0.0, 0.06, decay=0.03, gain=0.7)
    + glide("tri", 1200.0, 300.0, 0.18, 0.2, start=0.05),
    # someone starts / stops watching your screen: a high thin minor third up / down
    "viewer_started": arp("sq12", [88, 91], 0.05, 0.09, decay=0.05),
    "viewer_stopped": arp("sq12", [91, 88], 0.05, 0.09, decay=0.05),
    # someone turns their camera on / off: a noise "shutter" click, then a step up / down
    "camera_started": glide("noise", 12000.0, 12000.0, 0.03, 0.01)
    + arp("sq25", [84, 88], 0.05, 0.09, decay=0.05, start=0.035),
    "camera_stopped": glide("noise", 12000.0, 12000.0, 0.03, 0.01)
    + arp("sq25", [88, 84], 0.05, 0.09, decay=0.05, start=0.035),
    # you start / stop your own camera: a repeated note, then up / down
    "own_camera_started": arp("sq25", [77, 77, 81], 0.06, 0.1),
    "own_camera_stopped": arp("sq25", [81, 81, 77], 0.06, 0.1),
    # someone starts a plugin activity: a very fast sparkle run up
    "plugin_activity": arp("sq12", [84, 88, 91, 96], 0.03, 0.12, decay=0.05),
    # a plugin pushed an event: one pulse note with a tiny upward chirp
    "plugin_event": glide("sq25", hz(86), hz(89), 0.03, 0.05)
    + arp("sq25", [89], 0.0, 0.12, decay=0.05, start=0.03),
    # the server kicks you: a harsh noise hit and a fast falling buzz
    "kicked": glide("noise", 6000.0, 1500.0, 0.12, 0.04)
    + glide("sq50", 660.0, 140.0, 0.26, 0.12, gain=0.8),
    # the server bans you: three heavy falling hits, the last one long and low
    "banned": glide("noise", 4000.0, 1000.0, 0.1, 0.04)
    + glide("sq50", 330.0, 165.0, 0.18, 0.1, gain=0.8)
    + glide("noise", 3000.0, 800.0, 0.1, 0.04, start=0.22)
    + glide("sq50", 247.0, 123.0, 0.18, 0.1, gain=0.8, start=0.22)
    + glide("noise", 2000.0, 300.0, 0.3, 0.12, start=0.44)
    + glide("sq50", 196.0, 49.0, 0.6, 0.25, gain=0.8, start=0.44)
    + glide("tri", 98.0, 41.0, 0.6, 0.3, gain=0.9, start=0.44),
}


# --- Calm: soft sine, bell and marimba-like plucks with a slow attack ------------------------

# (partial ratio, level, decay factor): higher partials fade faster, like a struck bar or bell
TIMBRES = {
    "sine": [(1.0, 1.0, 1.0), (2.0, 0.25, 0.7)],
    "marimba": [(1.0, 1.0, 1.0), (3.93, 0.3, 0.5), (9.2, 0.05, 0.2)],
    "bell": [(1.0, 1.0, 1.0), (2.0, 0.3, 0.6), (2.76, 0.18, 0.45), (5.4, 0.06, 0.25)],
}
ATTACK = 0.025  # slow, rounded onset: no sharp transient


def calm_note(dur, spec):
    timbre, freq, decay, gain = spec
    n = int(RATE * dur)
    rel = int(RATE * 0.02)
    out = [0.0] * n
    for ratio, level, dfac in TIMBRES[timbre]:
        f = freq * ratio
        if f > 12000.0:
            continue
        w = 2 * math.pi * f / RATE
        tau = decay * dfac
        for i in range(n):
            out[i] += level * math.cos(w * i) * math.exp(-i / RATE / tau)
    for i in range(n):
        t = i / RATE
        att = 0.5 - 0.5 * math.cos(math.pi * t / ATTACK) if t < ATTACK else 1.0
        out[i] *= att * min(1.0, (n - i) / rel) * gain
    return out


def pluck(timbre, midis, step, ring, decay, gain=1.0, start=0.0):
    """Notes that start one after the other and keep ringing, like mallets on a bar."""
    return [(start + k * step, ring, (timbre, hz(m), decay, gain)) for k, m in enumerate(midis)]


# Same families as Retro Arcade: arrivals and starts rise, departures and stops fall, only softer.
CALM = {
    "user_joined": pluck("marimba", [67, 72], 0.11, 0.42, 0.088),
    "user_left": pluck("marimba", [72, 67], 0.11, 0.42, 0.088),
    "server_joined": pluck("sine", [60, 64], 0.12, 0.45, 0.096),
    "server_left": pluck("sine", [64, 60], 0.12, 0.45, 0.096),
    "mute": pluck("sine", [69, 64], 0.09, 0.32, 0.064),
    "unmute": pluck("sine", [64, 69], 0.09, 0.32, 0.064),
    "deafen": pluck("marimba", [67, 62, 57], 0.1, 0.36, 0.072),
    "undeafen": pluck("marimba", [57, 62, 67], 0.1, 0.36, 0.072),
    "message": pluck("bell", [79], 0.0, 0.6, 0.104),
    # you are mentioned: three high, bright bell notes, the clearest calm sound
    "mention": pluck("bell", [84, 88, 91], 0.1, 0.6, 0.096),
    "voice_join": pluck("marimba", [60, 64, 67, 72], 0.09, 0.5, 0.088),
    "channel_switch": pluck("marimba", [69, 74, 69], 0.09, 0.4, 0.064),
    "hang_up": pluck("sine", [67, 60, 55], 0.13, 0.55, 0.096),
    "quit": pluck("marimba", [72, 67, 64, 60], 0.13, 0.55, 0.096)
    + pluck("sine", [48], 0.0, 0.7, 0.16, gain=0.5, start=0.39),
    "party_started": pluck("bell", [67, 71, 74, 79], 0.09, 0.55, 0.096),
    "party_joined": pluck("marimba", [62, 69], 0.11, 0.45, 0.088),
    "party_left": pluck("marimba", [69, 62], 0.11, 0.45, 0.088),
    "share_started": pluck("sine", [65, 69, 72], 0.08, 0.45, 0.08),
    "share_stopped": pluck("sine", [72, 69, 65], 0.08, 0.45, 0.08),
    "viewer_started": pluck("bell", [81, 86], 0.1, 0.45, 0.072),
    "viewer_stopped": pluck("bell", [86, 81], 0.1, 0.45, 0.072),
    "camera_started": pluck("marimba", [76, 81], 0.07, 0.35, 0.056),
    "camera_stopped": pluck("marimba", [81, 76], 0.07, 0.35, 0.056),
    "own_camera_started": pluck("sine", [71, 71, 76], 0.09, 0.35, 0.056),
    "own_camera_stopped": pluck("sine", [76, 76, 71], 0.09, 0.35, 0.056),
    "plugin_activity": pluck("bell", [72, 76, 79, 84], 0.07, 0.5, 0.08),
    "plugin_event": pluck("marimba", [77], 0.0, 0.45, 0.08),
    # the server kicks you: a low minor fall
    "kicked": pluck("marimba", [64, 60, 56], 0.12, 0.5, 0.088),
    # the server bans you: slower and lower, ending on a long deep bell
    "banned": pluck("marimba", [62, 58, 55], 0.18, 0.5, 0.096)
    + pluck("bell", [43], 0.0, 0.9, 0.24, gain=0.6, start=0.54),
}


# --- Lo-fi: electric piano, muted guitar and vibraphone, tape wow and a faint vinyl crackle ---


class Lcg:
    """A tiny fixed random generator, so the noise is the same on every Python version."""

    def __init__(self, seed):
        self.state = seed & 0xFFFFFFFF

    def next(self):
        self.state = (self.state * 1664525 + 1013904223) & 0xFFFFFFFF
        return self.state / 2 ** 31 - 1.0  # -1 .. 1


def lowpass(out, cutoff):
    """Two gentle one-pole low-passes in a row: the dull, warm top end of an old recording."""
    c = 1.0 - math.exp(-2 * math.pi * cutoff / RATE)
    for _ in range(2):
        y = 0.0
        for i, v in enumerate(out):
            y += c * (v - y)
            out[i] = y
    return out


def wow(t, phase):
    """Tape wow and flutter: a slow, subtle drift of the pitch plus a faster, tinier wobble."""
    return 1.0 + 0.0025 * math.sin(2 * math.pi * 0.9 * t + phase) + 0.0006 * math.sin(
        2 * math.pi * 6.5 * t + 2 * phase)


def rhodes(n, freq, decay):
    """Electric piano: FM whose brightness fades quickly (the tine), over a soft sine body."""
    out = [0.0] * n
    ph, wphase = 0.0, freq * 0.37 % (2 * math.pi)
    for i in range(n):
        t = i / RATE
        ph += 2 * math.pi * freq * wow(t, wphase) / RATE
        index = 1.1 * math.exp(-t / 0.05) + 0.15
        s = math.sin(ph + index * math.sin(ph)) * math.exp(-t / decay)
        s += 0.2 * math.sin(3 * ph) * math.exp(-t / 0.03)  # bell-like partial of the tine strike
        s += 0.06 * math.sin(7 * ph) * math.exp(-t / 0.012)
        out[i] = s * min(1.0, t / 0.003)
    return out


def vibes(n, freq, decay):
    """Vibraphone: bar partials 1 : 4 : 10 with a gentle motor tremolo."""
    out = [0.0] * n
    ph, wphase = 0.0, freq * 0.53 % (2 * math.pi)
    for i in range(n):
        t = i / RATE
        ph += 2 * math.pi * freq * wow(t, wphase) / RATE
        s = math.sin(ph) * math.exp(-t / decay)
        s += 0.25 * math.sin(4 * ph) * math.exp(-t / (decay * 0.3))
        if freq * 10 < 12000.0:
            s += 0.05 * math.sin(10 * ph) * math.exp(-t / (decay * 0.1))
        trem = 1.0 - 0.12 * (0.5 - 0.5 * math.cos(2 * math.pi * 5.5 * t))
        out[i] = s * trem * min(1.0, t / 0.002)
    return out


def guitar(n, freq, decay):
    """Muted guitar pluck: Karplus-Strong string, palm-muted by a fast overall decay."""
    period = RATE / freq - 0.5  # the averaging loop filter adds half a sample of delay
    k, frac = int(period), period - int(period)
    rng = Lcg(int(freq * 100))
    burst, lp = [], 0.0
    for _ in range(k):
        lp += 0.5 * (rng.next() - lp)  # a soft, thumb-like pick instead of a bright noise burst
        burst.append(lp)
    mean = sum(burst) / k
    pad = k + 2  # silence before the string starts, so the delay line never reads before it
    y = [0.0] * (pad + n)
    for i in range(pad, pad + n):
        x = burst[i - pad] - mean if i - pad < k else 0.0
        d0 = (1 - frac) * y[i - k] + frac * y[i - k - 1]
        d1 = (1 - frac) * y[i - k - 1] + frac * y[i - k - 2]
        y[i] = x + 0.996 * 0.5 * (d0 + d1)
    return [v * math.exp(-i / RATE / decay) for i, v in enumerate(y[pad:])]


def thump(n, freq, decay):
    """A soft, low kick-drum thud: a sine falling an octave."""
    out = [0.0] * n
    ph = 0.0
    for i in range(n):
        t = i / RATE
        ph += 2 * math.pi * freq * (1.0 + math.exp(-t / 0.03)) / RATE
        out[i] = math.sin(ph) * math.exp(-t / decay) * min(1.0, t / 0.002)
    return out


def crackle(n, seed):
    """Vinyl crackle: a few quiet, sparse clicks; no continuous hiss."""
    rng = Lcg(seed)
    out = [0.0] * n
    for i in range(n - 8):
        if rng.next() > 1.0 - 2 * 18 / RATE:  # about 18 clicks per second
            amp = 0.04 + 0.03 * rng.next()
            for j, v in enumerate((1.0, -0.6, 0.3, -0.12)):
                out[i + j] += amp * v
    return out


LOFI_VOICES = {"rhodes": rhodes, "vibes": vibes, "guitar": guitar, "thump": thump}


def lofi_note(dur, spec):
    kind, freq, decay, gain, cutoff = spec
    n = int(RATE * dur)
    if kind == "crackle":
        return lowpass(crackle(n, int(freq)), 5000.0)
    out = LOFI_VOICES[kind](n, freq, decay)
    rel = int(RATE * 0.025)
    for i in range(n):
        out[i] *= min(1.0, (n - i) / rel) * gain
    return lowpass(out, cutoff)


def keys(kind, midis, step, ring, decay, gain=1.0, start=0.0, cutoff=3500.0):
    """Notes rolled one after the other and left ringing, like a quick jazzy arpeggio."""
    return [(start + k * step, ring, (kind, hz(m), decay, gain, cutoff))
            for k, m in enumerate(midis)]


def kick(freq, ring, decay, gain=1.0, start=0.0):
    return [(start, ring, ("thump", freq, decay, gain, 1200.0))]


# Same families as the other packs: arrivals and starts rise, departures and stops fall.
# Electric piano for people and voice, muted guitar for your own mic and camera, vibraphone
# for messages and the watch party; chords are maj7, min7 and 9th voicings.
LOFI = {
    "user_joined": keys("rhodes", [64, 67, 71], 0.08, 0.5, 0.16),
    "user_left": keys("rhodes", [71, 67, 64], 0.08, 0.5, 0.16),
    "server_joined": keys("rhodes", [53, 57, 60, 64], 0.08, 0.55, 0.18, cutoff=2800.0),
    "server_left": keys("rhodes", [64, 60, 57, 53], 0.08, 0.55, 0.18, cutoff=2800.0),
    "mute": keys("guitar", [69, 64], 0.08, 0.3, 0.09),
    "unmute": keys("guitar", [64, 69], 0.08, 0.3, 0.09),
    "deafen": keys("guitar", [67, 62, 58], 0.09, 0.35, 0.1)
    + keys("rhodes", [46], 0.0, 0.5, 0.15, gain=0.5, start=0.18, cutoff=2000.0),
    "undeafen": keys("rhodes", [46], 0.0, 0.3, 0.1, gain=0.5, cutoff=2000.0)
    + keys("guitar", [58, 62, 67], 0.09, 0.35, 0.1),
    "message": keys("vibes", [79, 84], 0.06, 0.5, 0.14),
    # you are mentioned: a high, bright vibraphone run over an electric-piano 9th, clearly on top
    "mention": keys("vibes", [84, 88, 91, 95], 0.06, 0.55, 0.13)
    + keys("rhodes", [62, 72, 76], 0.0, 0.5, 0.15, gain=0.5, cutoff=4500.0),
    "voice_join": keys("rhodes", [62, 65, 69, 72, 76], 0.06, 0.55, 0.16),
    "channel_switch": keys("guitar", [69, 74, 69], 0.08, 0.3, 0.09),
    "hang_up": keys("rhodes", [70, 65, 62], 0.12, 0.55, 0.16, cutoff=2800.0),
    "quit": keys("rhodes", [72, 69, 65, 62], 0.12, 0.5, 0.16, cutoff=2800.0)
    + keys("rhodes", [50, 57], 0.0, 0.8, 0.3, gain=0.5, start=0.42, cutoff=2000.0),
    "party_started": keys("vibes", [63, 67, 70, 74], 0.08, 0.6, 0.18)
    + keys("rhodes", [51], 0.0, 0.7, 0.25, gain=0.6, cutoff=2000.0),
    "party_joined": keys("vibes", [65, 72], 0.1, 0.5, 0.15),
    "party_left": keys("vibes", [72, 65], 0.1, 0.5, 0.15),
    "share_started": keys("rhodes", [65, 69, 72, 76], 0.05, 0.45, 0.13, cutoff=4500.0),
    "share_stopped": keys("rhodes", [76, 72, 69, 65], 0.05, 0.45, 0.13, cutoff=4500.0),
    "viewer_started": keys("rhodes", [79, 83], 0.09, 0.4, 0.11, cutoff=4500.0),
    "viewer_stopped": keys("rhodes", [83, 79], 0.09, 0.4, 0.11, cutoff=4500.0),
    "camera_started": keys("guitar", [76, 81], 0.07, 0.3, 0.08),
    "camera_stopped": keys("guitar", [81, 76], 0.07, 0.3, 0.08),
    "own_camera_started": keys("guitar", [71, 71, 76], 0.08, 0.3, 0.08),
    "own_camera_stopped": keys("guitar", [76, 76, 71], 0.08, 0.3, 0.08),
    "plugin_activity": keys("guitar", [79, 83, 86, 91], 0.05, 0.35, 0.1),
    "plugin_event": keys("vibes", [74], 0.0, 0.4, 0.12)
    + keys("guitar", [81], 0.0, 0.3, 0.08, start=0.03),
    # the server kicks you: a soft kick drum under a dark, falling minor line
    "kicked": kick(55.0, 0.3, 0.1)
    + keys("rhodes", [62, 58, 53], 0.1, 0.45, 0.15, cutoff=1800.0),
    # the server bans you: two kicks, a slower, lower fall and a long low chord
    "banned": kick(55.0, 0.3, 0.1)
    + keys("rhodes", [60, 56, 51], 0.16, 0.45, 0.15, cutoff=1500.0)
    + kick(45.0, 0.5, 0.18, start=0.48)
    + keys("rhodes", [39, 46, 49], 0.0, 0.95, 0.35, gain=0.6, start=0.48, cutoff=1200.0),
}
for _name, _notes in LOFI.items():
    _end = max(start + dur for start, dur, _ in _notes)
    _notes.append((0.0, _end, ("crackle", zlib.crc32(_name.encode()), 0.0, 1.0, 0.0)))


PACKS = [
    ("retro-arcade.mcsounds", "Retro Arcade",
     "8-bit square and triangle wave blips and short arpeggios, like an old game console.",
     RETRO, retro_note),
    ("calm.mcsounds", "Calm",
     "Soft sine, bell and marimba tones with a slow attack, gentle enough for long sessions.",
     CALM, calm_note),
    ("lo-fi.mcsounds", "Lo-fi",
     "Warm electric piano, muted guitar and vibraphone with jazzy chords, a little tape wobble "
     "and a faint vinyl crackle.",
     LOFI, lofi_note),
]


def loudest_100ms_db(samples):
    win = RATE // 10
    sq = [v * v for v in samples] + [0.0] * win
    acc = sum(sq[:win])
    best = acc
    for i in range(win, len(sq)):
        acc += sq[i] - sq[i - win]
        best = max(best, acc)
    return 10 * math.log10(best / win)


def wav_bytes(samples):
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<h", round(v * 32767)) for v in samples))
    return buf.getvalue()


def add(z, name, data):
    info = zipfile.ZipInfo(name, ZIP_DATE)
    info.compress_type = zipfile.ZIP_DEFLATED
    info.external_attr = 0o644 << 16
    info.create_system = 3
    z.writestr(info, data, compresslevel=9)


here = os.path.dirname(os.path.abspath(__file__))
too_loud = []
for filename, title, description, sounds, render in PACKS:
    assert sorted(sounds) == sorted(NAMES), title
    manifest = {"format": 1, "name": title, "author": "Mumcord", "version": "1.0",
                "description": description}
    with zipfile.ZipFile(os.path.join(here, filename), "w") as z:
        add(z, "manifest.json", (json.dumps(manifest, indent=2) + "\n").encode())
        for name in NAMES:
            samples = mix(sounds[name], render)
            rms = loudest_100ms_db(samples)
            # bundled packs must stay under the app's loudness cap so it never turns them down
            if rms > RMS_CAP_DB:
                too_loud.append(f"{title}/{name}: loudest 100 ms is {rms:.1f} dBFS")
            add(z, name + ".wav", wav_bytes(samples))
# a failed check means a sound needs a faster decay or more space between its notes
assert not too_loud, "\n".join(too_loud)
