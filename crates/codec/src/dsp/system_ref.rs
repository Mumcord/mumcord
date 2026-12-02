//! Second far-end reference: the complete sound of the output device ("system sound").
//!
//! The playback reference of [`echo_ref`](super::echo_ref) only holds what this process plays.
//! A capture of the output device also holds what every other application plays, and it already
//! contains the process's own playback. The echo canceller must therefore be fed from exactly one
//! of the two, never from both: the same sound at two different times would confuse it.
//!
//! The capture is optional and can stall or disappear at any time, so the send path decides per
//! microphone frame which reference feeds the canceller, from counters only:
//!
//! - the system reference while it delivers, from its first frame on;
//! - the own reference once the system reference delivered nothing for [`STALL_FRAMES`]
//!   microphone frames in a row;
//! - the system reference again after it delivered [`RETURN_FRAMES`] frames without such a stall.
//!
//! Without a capture nothing ever arrives, and the chain behaves exactly as it does without this
//! module.
//!
//! The ring is a second [`echo_reference`](super::echo_reference) pair, so capacity and drop
//! policy are the ones of the own reference: the producer never waits, and a full ring drops the
//! new frame and counts it.

use super::controls::DspControls;
use super::echo_ref::EchoRefConsumer;
use crate::Frame;

/// Microphone frames without a single system frame after which the own reference takes over
/// (200 ms). Short enough that a lost capture is barely heard, long enough for the bursts of a
/// capture that delivers several frames at once.
pub(super) const STALL_FRAMES: u32 = 20;
/// System frames that must arrive without a stall before the system reference is used (1 s), so
/// a capture that only stutters does not make the canceller re-adapt again and again.
pub(super) const RETURN_FRAMES: u32 = 100;

/// The reference that feeds the echo canceller for one microphone frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// What this process plays (the playback tap).
    Own,
    /// What the output device plays (the system capture).
    System,
}

/// The selection rule. Pure counting, so it is deterministic and testable without audio.
#[derive(Debug)]
pub(super) struct Selector {
    source: Source,
    /// Microphone frames in a row without a system frame.
    silent: u32,
    /// System frames received since the last stall, counted while the own reference is in use.
    /// Starts fulfilled: the wait of [`RETURN_FRAMES`] is for a capture that stalled, not for one
    /// that delivers for the first time.
    delivered: u32,
}

impl Default for Selector {
    fn default() -> Self {
        Self {
            source: Source::Own,
            silent: 0,
            delivered: RETURN_FRAMES,
        }
    }
}

impl Selector {
    /// Decides the source for the microphone frame that is about to be processed. `pending` is
    /// the number of system frames waiting for it.
    pub(super) fn update(&mut self, pending: usize) -> Source {
        if pending == 0 {
            self.silent = self.silent.saturating_add(1);
            if self.silent >= STALL_FRAMES {
                // Only a capture that was in use or on its way back starts over. One that never
                // delivered has not stalled: it is still used from its first frame.
                if self.source == Source::System || self.delivered < RETURN_FRAMES {
                    self.delivered = 0;
                }
                self.source = Source::Own;
            }
        } else {
            self.silent = 0;
            if self.source == Source::Own {
                if self.delivered >= RETURN_FRAMES {
                    self.source = Source::System;
                    self.delivered = 0;
                } else {
                    self.delivered = self
                        .delivered
                        .saturating_add(u32::try_from(pending).unwrap_or(u32::MAX));
                }
            }
        }
        self.source
    }
}

/// Send-path end of the system reference: its ring plus the selection rule.
pub(super) struct SystemReference {
    consumer: EchoRefConsumer,
    selector: Selector,
    source: Source,
}

impl SystemReference {
    pub(super) fn new(consumer: EchoRefConsumer) -> Self {
        Self {
            consumer,
            selector: Selector::default(),
            source: Source::Own,
        }
    }

    /// Decides which reference feeds the canceller for the next microphone frame and publishes
    /// changes to `controls`. With `wanted` off the rule starts over.
    pub(super) fn select(&mut self, wanted: bool, controls: &DspControls) -> Source {
        let source = if wanted {
            self.selector.update(self.consumer.pending())
        } else {
            self.selector = Selector::default();
            Source::Own
        };
        if source != self.source {
            // Leaving the system reference while it is still wanted means the capture stalled.
            if wanted && source == Source::Own {
                controls.count_system_reference_fallback();
            }
            controls.publish_system_reference_active(source == Source::System);
            self.source = source;
        }
        source
    }

    /// Pops the oldest system frame, if a complete one is queued.
    pub(super) fn pop(&mut self, frame: &mut Frame) -> bool {
        self.consumer.pop(frame)
    }
}
