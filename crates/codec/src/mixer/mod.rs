//! Playback mixer: sums all remote speakers into 10 ms playback frames.
//!
//! [`Mixer`] is the allocation-free core: per-speaker jitter buffers, local
//! volume (0–200 %) and mute (FR-1.18/1.19), the global discard switch for
//! audio that only arrives because we listen to followed channels (FR-1.31),
//! 3D placement of voices that carry a position (FR-1.41, see [`crate::spatial`]),
//! talking-state events, an optional mix-in frame (notification sounds,
//! mic-test loopback) and a limiter. Output is stereo. [`Playback`] runs it on its own thread
//! and paces it against a [`PlaybackSink`] (the device `FrameSink` of `mumcord-audio`).

mod playback;
pub mod share;
#[cfg(test)]
mod tests;

pub use playback::{
    FrameTime, LOW_LATENCY_QUEUE_MS, PERIOD_HEADROOM_MS, PacketSender, Playback, PlaybackConfig,
    PlaybackError, PlaybackPorts, PlaybackSink, PlaybackStats, ThreadStart, downmix,
};

use std::sync::Arc;
use std::time::Instant;

use crate::codec::{CodecError, MAX_PACKET_BYTES};
use crate::jitter::{JitterBuffer, Pull};
use crate::recording::RecordTap;
use crate::spatial::{Listener, Placement, Spatializer};
use crate::{FRAME_SAMPLES, Frame};
use share::{GAIN_DOWN_STEP, GAIN_UP_STEP, ShareGain};

/// Sees and may change the audio of every mixed frame: each voice before it is placed and
/// added up, and the final stereo mix (the audio callbacks of Mumble plugins, spec 19 phase
/// C). Called on the playback thread, so it must not block, allocate or wait.
pub trait MixHook: Send {
    /// A new frame begins.
    fn begin(&mut self);
    /// One voice (speaker slot and session) about to be mixed.
    fn source(&mut self, slot: usize, session: u32, frame: &mut Frame);
    /// All voices of the frame were handed over.
    fn end(&mut self);
    /// The final mix, after the limiter.
    fn output(&mut self, left: &mut Frame, right: &mut Frame);
}

/// Speakers that can be buffered at the same time. Slots are created up front
/// (no allocation while playing) and reused once a speaker falls silent.
pub const MAX_SPEAKERS: usize = 32;
/// Sessions whose volume/mute settings are remembered.
pub const MAX_SPEAKER_SETTINGS: usize = 1024;
/// Highest per-person volume (200 %).
pub const MAX_VOLUME: f32 = 2.0;

/// Limiter ceiling; the soft clipper above it absorbs what the limiter's
/// gain ramp lets through at the start of a loud frame.
const LIMIT: f32 = 0.9;
/// Limiter release per 10 ms frame (≈ 50 ms time constant).
const LIMITER_RELEASE: f32 = 0.18;

/// One incoming voice packet as delivered by the voice transport.
#[derive(Clone)]
pub struct VoicePacket {
    pub session: u32,
    /// Sender's sequence number (counts 10 ms frames).
    pub seq: u64,
    /// The sender's last packet of a talk burst.
    pub is_last: bool,
    /// The packet reached us only because we are a listener of a channel (Follow or Listen).
    pub via_listener: bool,
    /// The packet is a whisper or shout to us, not channel talk; never recorded (FR-26.10).
    pub whisper: bool,
    /// When the packet was received; drives the jitter estimate.
    pub arrival: Instant,
    /// The speaker's position (positional audio), if the packet carries one.
    pub position: Option<[f32; 3]>,
    len: usize,
    payload: [u8; MAX_PACKET_BYTES],
}

impl VoicePacket {
    /// Returns `None` if the Opus payload exceeds [`MAX_PACKET_BYTES`].
    pub fn new(
        session: u32,
        seq: u64,
        opus: &[u8],
        is_last: bool,
        via_listener: bool,
        arrival: Instant,
    ) -> Option<Self> {
        let mut payload = [0; MAX_PACKET_BYTES];
        payload.get_mut(..opus.len())?.copy_from_slice(opus);
        Some(Self {
            session,
            seq,
            is_last,
            via_listener,
            whisper: false,
            arrival,
            position: None,
            len: opus.len(),
            payload,
        })
    }

    /// The same packet carrying the speaker's position.
    pub fn with_position(mut self, position: Option<[f32; 3]>) -> Self {
        self.position = position;
        self
    }

    /// The same packet marked as a whisper or shout.
    pub fn with_whisper(mut self, whisper: bool) -> Self {
        self.whisper = whisper;
        self
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload[..self.len]
    }
}

/// A remote speaker started or stopped talking (audibly or not).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TalkEvent {
    pub session: u32,
    pub talking: bool,
}

/// Counters for diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MixerStats {
    /// Packets dropped because all speaker slots were busy.
    pub packets_no_slot: u64,
    pub late_packets: u64,
    /// Lost or late 10 ms frames rebuilt by FEC or concealment while a stream was active.
    pub concealed_frames: u64,
    /// 10 ms frames decoded from received packets; with `concealed_frames` the share of
    /// received voice that had to be rebuilt.
    pub received_frames: u64,
    /// Largest jitter-buffer target delay of the speakers playing, in ms. Kept from the last
    /// stream while nobody talks, so a reading between bursts still shows the buffer in use
    /// (0 only before anyone talked).
    pub jitter_delay_ms: u64,
}

#[derive(Clone, Copy)]
struct Settings {
    /// Linear gain derived from the slider volume by [`volume_gain`].
    gain: f32,
    muted: bool,
    /// Extra linear gain for this person's audio that arrives only through channel
    /// listening: 0 while their channel is merely followed (FR-1.31), above 0 while it is
    /// listened to (spec 17).
    listen_gain: f32,
    /// Whether that audio also follows the mixer's listen duck level (auto-lower, FR-17.24).
    listen_lower: bool,
    /// A bot does not count as someone talking (see [`Mixer::voice_heard`]).
    bot: bool,
}

const DEFAULT_SETTINGS: Settings = Settings {
    gain: 1.0,
    muted: false,
    listen_gain: 0.0,
    listen_lower: false,
    bot: false,
};

/// Gain for a slider volume (0.0–2.0). Loudness is heard logarithmically, so a
/// linear gain would make the slider feel nearly dead (50 % is only −6 dB, and
/// 200 % is only +6 dB, which the limiter eats on normal speech). The cubic
/// curve – the convention desktop mixers use – gives −18 dB at 50 % and
/// +18 dB at 200 % while keeping 100 % at unity.
pub fn volume_gain(volume: f32) -> f32 {
    volume.clamp(0.0, MAX_VOLUME).powi(3)
}

struct Speaker {
    session: Option<u32>,
    jitter: JitterBuffer,
    /// Gain applied at the end of the last frame (ramped to avoid clicks).
    gain: f32,
    talking: bool,
    via_listener: bool,
    /// The latest packet was a whisper or shout.
    whisper: bool,
    /// Position from the latest packet; `None` plays the voice unplaced.
    position: Option<[f32; 3]>,
    spatial: Spatializer,
    /// Forgotten by the caller; freed (with a stop event) on the next mix.
    released: bool,
    /// Stats already folded into the mixer totals.
    counted_late: u64,
    counted_concealed: u64,
    counted_decoded: u64,
}

pub struct Mixer {
    speakers: Vec<Speaker>,
    settings: Vec<(u32, Settings)>,
    /// Voices with a position are placed around this listener while it has a pose.
    listener: Option<Arc<Listener>>,
    /// Level that auto-lowered listened voices fade to (FR-17.24); 1 when nothing is lowered.
    listen_duck: Arc<ShareGain>,
    /// The duck level reached at the end of the last frame, ramping towards `listen_duck`.
    listen_duck_now: f32,
    limiter_gain: f32,
    scratch: Box<Frame>,
    stats: MixerStats,
    /// Hands each recorded voice to the recording writer while a recording runs (spec 26).
    record: Option<RecordTap>,
    hook: Option<Box<dyn MixHook>>,
    voice_heard: bool,
}

impl Mixer {
    pub fn new() -> Result<Self, CodecError> {
        let speakers = (0..MAX_SPEAKERS)
            .map(|_| {
                Ok(Speaker {
                    session: None,
                    jitter: JitterBuffer::new()?,
                    gain: 0.0,
                    talking: false,
                    via_listener: false,
                    whisper: false,
                    position: None,
                    spatial: Spatializer::default(),
                    released: false,
                    counted_late: 0,
                    counted_concealed: 0,
                    counted_decoded: 0,
                })
            })
            .collect::<Result<_, CodecError>>()?;
        Ok(Self {
            speakers,
            settings: Vec::with_capacity(MAX_SPEAKER_SETTINGS),
            listener: None,
            listen_duck: Arc::default(),
            listen_duck_now: 1.0,
            limiter_gain: 1.0,
            scratch: Box::new([0.0; FRAME_SAMPLES]),
            stats: MixerStats::default(),
            record: None,
            hook: None,
            voice_heard: false,
        })
    }

    /// Lets `hook` see and change every mixed frame; set before playback starts.
    pub fn set_hook(&mut self, hook: Option<Box<dyn MixHook>>) {
        self.hook = hook;
    }

    /// Routes a packet to its speaker's jitter buffer. `arrival_ms` is on the
    /// same monotonic clock as the `now_ms` given to [`mix`](Self::mix).
    pub fn push_packet(&mut self, packet: &VoicePacket, arrival_ms: u64) {
        let Some(idx) = self.slot_for(packet.session) else {
            self.stats.packets_no_slot += 1;
            return;
        };
        let speaker = &mut self.speakers[idx];
        speaker.via_listener = packet.via_listener;
        speaker.whisper = packet.whisper;
        speaker.position = packet.position;
        speaker
            .jitter
            .push(packet.seq, packet.payload(), packet.is_last, arrival_ms);
    }

    /// Sets a person's local volume (0.0–2.0 = 0–200 %). Returns `false` if
    /// the settings table is full.
    pub fn set_volume(&mut self, session: u32, volume: f32) -> bool {
        let gain = volume_gain(volume);
        self.update_settings(session, |s| s.gain = gain)
    }

    /// Mutes or unmutes a person locally. Returns `false` if the settings table is full.
    pub fn set_muted(&mut self, session: u32, muted: bool) -> bool {
        self.update_settings(session, |s| s.muted = muted)
    }

    /// Marks a session as a bot. Returns `false` if the settings table is full.
    pub fn set_bot(&mut self, session: u32, bot: bool) -> bool {
        self.update_settings(session, |s| s.bot = bot)
    }

    /// Whether the last mixed frame let the user hear a person talk (half duplex, FR-5.169):
    /// listened channels and whispers count; people who are muted locally or turned down to
    /// zero, bots, and everything mixed in (notification sounds, screen shares) do not.
    pub fn voice_heard(&self) -> bool {
        self.voice_heard
    }

    /// Forgets a session (the person left the server): settings and buffer.
    pub fn forget_speaker(&mut self, session: u32) {
        self.settings.retain(|(s, _)| *s != session);
        for speaker in &mut self.speakers {
            if speaker.session == Some(session) {
                speaker.released = true;
            }
        }
    }

    /// Linear gain for a person's audio that arrives only through channel listening
    /// (default 0: followed channels are muted locally, FR-1.31; 1 plays a listened channel
    /// at its normal level, spec 17). It multiplies with the person's volume and never
    /// touches audio from the own channel. With `lower` that audio additionally follows the
    /// listen duck level (FR-17.24). Returns `false` if the settings table is full.
    pub fn set_listen_gain(&mut self, session: u32, gain: f32, lower: bool) -> bool {
        let gain = gain.max(0.0);
        self.update_settings(session, |s| {
            s.listen_gain = gain;
            s.listen_lower = lower;
        })
    }

    /// The level auto-lowered listened voices fade to, shared with the engine. The mixer
    /// ramps to it with the timing of the video ducking (FR-17.25).
    pub fn set_listen_duck(&mut self, level: Arc<ShareGain>) {
        self.listen_duck_now = level.get();
        self.listen_duck = level;
    }

    /// Low-latency mode (issue #156) for every speaker's jitter buffer, current and future.
    pub fn set_low_latency(&mut self, on: bool) {
        for speaker in &mut self.speakers {
            speaker.jitter.set_low_latency(on);
        }
    }

    /// The listener voices are placed around (positional audio).
    pub fn set_listener(&mut self, listener: Arc<Listener>) {
        self.listener = Some(listener);
    }

    /// Starts or stops handing voices to a recording; returns the previous tap so it is not
    /// dropped here (the caller decides where its memory is freed).
    pub fn set_record_tap(&mut self, tap: Option<RecordTap>) -> Option<RecordTap> {
        std::mem::replace(&mut self.record, tap)
    }

    pub fn stats(&self) -> MixerStats {
        self.stats
    }

    /// Mixes the next 10 ms into `left`/`right`. `mix_in` is added unscaled to
    /// both after the speakers (notification sounds, mic-test loopback).
    /// Talking changes are reported through `on_event`. Returns whether the frame carries sound
    /// (a voice or mix-in), as opposed to the silence played while nobody talks.
    pub fn mix(
        &mut self,
        left: &mut Frame,
        right: &mut Frame,
        mix_in: Option<&Frame>,
        now_ms: u64,
        on_event: &mut dyn FnMut(TalkEvent),
    ) -> bool {
        left.fill(0.0);
        right.fill(0.0);
        let listener = self.listener.as_ref().and_then(|l| l.state());
        self.ramp_listen_duck();
        let mut jitter_delay_ms = None;
        let mut audible = mix_in.is_some();
        self.voice_heard = false;
        let recording_at = self
            .record
            .as_ref()
            .filter(|tap| !tap.paused())
            .map(|_| Instant::now());
        if let Some(hook) = self.hook.as_mut() {
            hook.begin();
        }
        for idx in 0..self.speakers.len() {
            let Some(session) = self.speakers[idx].session else {
                continue;
            };
            if self.speakers[idx].released {
                self.free_slot(idx, on_event);
                continue;
            }
            let target_gain = self.target_gain(idx, session);
            let Settings {
                muted: locally_muted,
                bot,
                ..
            } = self.settings_of(session);
            let speaker = &mut self.speakers[idx];
            let pull = speaker.jitter.pull(&mut self.scratch, now_ms);
            if speaker.jitter.is_playing() != speaker.talking {
                speaker.talking = !speaker.talking;
                on_event(TalkEvent {
                    session,
                    talking: speaker.talking,
                });
            }
            self.voice_heard |= speaker.talking && target_gain > 0.0 && !bot;
            if pull == Pull::Silent {
                speaker.spatial.silence();
            } else {
                audible = true;
                if let Some(hook) = self.hook.as_mut() {
                    hook.source(idx, session, &mut self.scratch);
                }
                // The recording is the call in the own channel at original levels: no
                // listened channels, whispers or locally muted people (FR-26.9 to FR-26.11).
                if let (Some(at), Some(tap)) = (recording_at, self.record.as_mut())
                    && !speaker.via_listener
                    && !speaker.whisper
                    && !locally_muted
                {
                    tap.push(session, at, &self.scratch[..]);
                }
                let delay = speaker.jitter.target_delay_ms();
                jitter_delay_ms = Some(jitter_delay_ms.map_or(delay, |d: u64| d.max(delay)));
                // Listened voices play flat: their positions describe a game the listener
                // is usually not in (FR-17.33).
                let placement = match (&listener, speaker.position) {
                    (Some(l), Some(p)) if !speaker.via_listener => Placement::at(l, p),
                    _ => Placement::CENTER,
                };
                speaker.spatial.render(
                    &self.scratch,
                    &placement,
                    speaker.gain,
                    target_gain,
                    left,
                    right,
                );
            }
            speaker.gain = target_gain;

            let stats = speaker.jitter.stats();
            let concealed = stats.concealed_frames + stats.fec_frames;
            self.stats.late_packets += stats.late_packets - speaker.counted_late;
            self.stats.concealed_frames += concealed - speaker.counted_concealed;
            self.stats.received_frames += stats.decoded_frames - speaker.counted_decoded;
            speaker.counted_late = stats.late_packets;
            speaker.counted_concealed = concealed;
            speaker.counted_decoded = stats.decoded_frames;
        }
        if let Some(hook) = self.hook.as_mut() {
            hook.end();
        }
        if let Some(delay) = jitter_delay_ms {
            self.stats.jitter_delay_ms = delay;
        }
        if let Some(extra) = mix_in {
            for ((l, r), e) in left.iter_mut().zip(right.iter_mut()).zip(extra.iter()) {
                *l += e;
                *r += e;
            }
        }
        self.limit(left, right);
        if let Some(hook) = self.hook.as_mut() {
            hook.output(left, right);
        }
        audible
    }

    fn target_gain(&self, idx: usize, session: u32) -> f32 {
        let speaker = &self.speakers[idx];
        let settings = self.settings_of(session);
        if settings.muted {
            0.0
        } else if speaker.via_listener {
            let duck = if settings.listen_lower {
                self.listen_duck_now
            } else {
                1.0
            };
            settings.gain * settings.listen_gain * duck
        } else {
            settings.gain
        }
    }

    /// Moves the listen duck level one frame towards its target. Every speaker's gain is
    /// ramped across the frame anyway, so the fade has no steps.
    fn ramp_listen_duck(&mut self) {
        let target = self.listen_duck.get();
        let frame = FRAME_SAMPLES as f32;
        self.listen_duck_now = if target < self.listen_duck_now {
            (self.listen_duck_now - GAIN_DOWN_STEP * frame).max(target)
        } else {
            (self.listen_duck_now + GAIN_UP_STEP * frame).min(target)
        };
    }

    fn settings_of(&self, session: u32) -> Settings {
        self.settings
            .iter()
            .find(|(s, _)| *s == session)
            .map_or(DEFAULT_SETTINGS, |(_, settings)| *settings)
    }

    fn update_settings(&mut self, session: u32, change: impl FnOnce(&mut Settings)) -> bool {
        if let Some((_, settings)) = self.settings.iter_mut().find(|(s, _)| *s == session) {
            change(settings);
            return true;
        }
        if self.settings.len() == MAX_SPEAKER_SETTINGS {
            return false;
        }
        let mut settings = DEFAULT_SETTINGS;
        change(&mut settings);
        self.settings.push((session, settings));
        true
    }

    /// The slot of `session`, or a newly assigned one: a free slot first,
    /// otherwise the silent speaker heard least recently.
    fn slot_for(&mut self, session: u32) -> Option<usize> {
        let speakers = &self.speakers;
        if let Some(idx) = speakers
            .iter()
            .position(|s| s.session == Some(session) && !s.released)
        {
            return Some(idx);
        }
        let idx = speakers
            .iter()
            .position(|s| s.session.is_none())
            .or_else(|| {
                speakers
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.jitter.is_idle() && !s.talking && !s.released)
                    .min_by_key(|(_, s)| s.jitter.last_arrival_ms())
                    .map(|(i, _)| i)
            })?;
        let speaker = &mut self.speakers[idx];
        speaker.session = Some(session);
        speaker.jitter.reset();
        speaker.gain = 0.0;
        speaker.position = None;
        speaker.spatial.reset();
        speaker.counted_late = 0;
        speaker.counted_concealed = 0;
        speaker.counted_decoded = 0;
        Some(idx)
    }

    fn free_slot(&mut self, idx: usize, on_event: &mut dyn FnMut(TalkEvent)) {
        let speaker = &mut self.speakers[idx];
        if let (true, Some(session)) = (speaker.talking, speaker.session) {
            on_event(TalkEvent {
                session,
                talking: false,
            });
        }
        speaker.session = None;
        speaker.talking = false;
        speaker.released = false;
        speaker.jitter.reset();
        speaker.counted_late = 0;
        speaker.counted_concealed = 0;
        speaker.counted_decoded = 0;
    }

    /// Peak limiter linked over both channels (instant attack, ramped within
    /// the frame) followed by a soft clipper, so the sum never exceeds full scale.
    fn limit(&mut self, left: &mut Frame, right: &mut Frame) {
        let peak = left
            .iter()
            .chain(right.iter())
            .fold(0.0f32, |p, s| p.max(s.abs()));
        let desired = if peak > LIMIT { LIMIT / peak } else { 1.0 };
        let start = self.limiter_gain;
        let end = if desired < start {
            desired
        } else {
            start + (desired - start) * LIMITER_RELEASE
        };
        self.limiter_gain = end;
        let step = (end - start) / FRAME_SAMPLES as f32;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let gain = start + step * (i + 1) as f32;
            *l = soft_clip(*l * gain);
            *r = soft_clip(*r * gain);
        }
    }
}

/// Identity up to [`LIMIT`], then a tanh curve that approaches 1.0.
fn soft_clip(x: f32) -> f32 {
    let magnitude = x.abs();
    if magnitude <= LIMIT {
        return x;
    }
    let headroom = 1.0 - LIMIT;
    let shaped = LIMIT + headroom * ((magnitude - LIMIT) / headroom).tanh();
    shaped.copysign(x)
}
