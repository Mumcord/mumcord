//! When a device loopback reopens its stream on its own: after the output device changed or
//! the stream broke (an unplugged device, a new system default). Reopening at once keeps the
//! cancelling going within a moment (FR-20.6); the limit keeps a device that fails over and over
//! from being opened in a tight loop. Past the limit the capture gives up, and its owner retries
//! at its slower pace (FR-20.14).

use std::time::{Duration, Instant};

/// Attempts allowed within [`WINDOW`].
const ATTEMPTS: usize = 5;
/// The span the attempts are counted over.
const WINDOW: Duration = Duration::from_secs(10);
/// Pause after an attempt that failed, so a device that is still appearing gets a moment.
pub(super) const PAUSE: Duration = Duration::from_millis(500);

/// The recent reopen attempts of one capture.
#[derive(Debug, Default)]
pub(super) struct Reopen {
    attempts: [Option<Instant>; ATTEMPTS],
}

impl Reopen {
    /// Whether another attempt is allowed at `now`; counts it if so.
    pub(super) fn allow(&mut self, now: Instant) -> bool {
        let slot = self
            .attempts
            .iter_mut()
            .find(|at| at.is_none_or(|at| now.saturating_duration_since(at) >= WINDOW));
        match slot {
            Some(slot) => {
                *slot = Some(now);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_attempts_then_a_pause() {
        let start = Instant::now();
        let mut reopen = Reopen::default();
        for i in 0..ATTEMPTS {
            assert!(reopen.allow(start + PAUSE * i as u32), "attempt {i}");
        }
        assert!(!reopen.allow(start + Duration::from_secs(3)));
        // The first attempt has left the window: one more is allowed, then none again.
        assert!(reopen.allow(start + WINDOW));
        assert!(!reopen.allow(start + WINDOW));
    }

    #[test]
    fn occasional_changes_are_always_followed() {
        let start = Instant::now();
        let mut reopen = Reopen::default();
        for minute in 0..60 {
            assert!(reopen.allow(start + Duration::from_secs(60 * minute)));
        }
    }
}
