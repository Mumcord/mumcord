//! When and how far other applications are lowered (FR-28.3 – FR-28.7, FR-28.12): a pure state
//! machine from the settings, the talking input and the time to one gain. Who talks is decided
//! by the UI from the server state; this only adds the release delay and the fades.

use std::time::{Duration, Instant};

/// How long the apps stay lowered after the last talker stopped: the release delay of "Video
/// sound" (`RELEASE_DELAY_MS` in `ui/src/features/watchparty/ducking.ts`).
pub(crate) const HOLD: Duration = Duration::from_millis(650);
/// Time for lowering from full volume to the lowered level.
pub(crate) const FADE_DOWN: Duration = Duration::from_millis(200);
/// Time for rising from the lowered level back to full volume.
pub(crate) const FADE_UP: Duration = Duration::from_millis(600);

/// The settings the controller follows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DuckSettings {
    pub enabled: bool,
    /// The lowered gain, 0.1–0.8.
    pub level: f64,
    /// "Also lower them while I talk".
    pub while_self: bool,
}

impl Default for DuckSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            level: 0.3,
            while_self: false,
        }
    }
}

/// The gain applied to other applications' volume: 1.0 is untouched.
#[derive(Debug)]
pub(crate) struct Controller {
    settings: DuckSettings,
    others: bool,
    me: bool,
    gain: f64,
    /// Lowered until then, although nobody talks any more (FR-28.7).
    hold_until: Option<Instant>,
    at: Instant,
}

impl Controller {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            settings: DuckSettings::default(),
            others: false,
            me: false,
            gain: 1.0,
            hold_until: None,
            at: now,
        }
    }

    pub(crate) fn set_settings(&mut self, settings: DuckSettings, now: Instant) {
        self.advance(now);
        self.settings = settings;
        if !settings.enabled {
            // Off restores without the release delay (FR-28.12).
            self.hold_until = None;
        }
        self.update_hold(now);
    }

    /// Whether other people in the own channel talk, and whether the user does.
    pub(crate) fn set_talking(&mut self, others: bool, me: bool, now: Instant) {
        self.advance(now);
        let was = self.wanted();
        self.others = others;
        self.me = me;
        if was && !self.wanted() {
            self.hold_until = Some(now + HOLD);
        }
        self.update_hold(now);
    }

    /// The gain at `now`.
    pub(crate) fn gain(&mut self, now: Instant) -> f64 {
        self.advance(now);
        self.gain
    }

    /// Whether the gain still changes on its own (a fade or a pending release).
    pub(crate) fn moving(&self) -> bool {
        self.hold_until.is_some() || (self.gain - self.target()).abs() > f64::EPSILON
    }

    fn wanted(&self) -> bool {
        self.settings.enabled && (self.others || (self.me && self.settings.while_self))
    }

    fn update_hold(&mut self, now: Instant) {
        if self.wanted()
            || !self.settings.enabled
            || self.hold_until.is_some_and(|until| now >= until)
        {
            self.hold_until = None;
        }
    }

    fn target(&self) -> f64 {
        if self.wanted() || self.hold_until.is_some() {
            self.settings.level
        } else {
            1.0
        }
    }

    /// Moves the gain towards the target for the time since the last call. A hold that ends
    /// in between starts the rise at its end, not at `now`.
    fn advance(&mut self, now: Instant) {
        if let Some(until) = self.hold_until
            && now >= until
        {
            self.fade(until);
            self.hold_until = None;
        }
        self.fade(now);
    }

    fn fade(&mut self, to: Instant) {
        let elapsed = to.saturating_duration_since(self.at).as_secs_f64();
        self.at = self.at.max(to);
        let target = self.target();
        // The speed is set by the full span, so a lowered level near 1.0 still fades in time.
        let span = (1.0 - self.settings.level).max(0.2);
        if target < self.gain {
            self.gain = (self.gain - elapsed * span / FADE_DOWN.as_secs_f64()).max(target);
        } else {
            self.gain = (self.gain + elapsed * span / FADE_UP.as_secs_f64()).min(target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> DuckSettings {
        DuckSettings {
            enabled: true,
            level: 0.3,
            while_self: false,
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_talker_lowers_within_the_fade_and_the_release_waits_before_rising() {
        let t0 = Instant::now();
        let mut c = Controller::new(t0);
        c.set_settings(on(), t0);
        c.set_talking(true, false, t0);
        assert!((c.gain(t0 + ms(100)) - 0.65).abs() < 1e-9, "half way down");
        assert!((c.gain(t0 + FADE_DOWN) - 0.3).abs() < 1e-9);
        let stop = t0 + ms(1000);
        c.set_talking(false, false, stop);
        assert!((c.gain(stop + HOLD - ms(1)) - 0.3).abs() < 1e-9, "held");
        assert!(c.moving());
        let half_up = c.gain(stop + HOLD + ms(300));
        assert!((half_up - 0.65).abs() < 1e-9, "half way up: {half_up}");
        assert!((c.gain(stop + HOLD + FADE_UP) - 1.0).abs() < 1e-9);
        assert!(!c.moving());
    }

    #[test]
    fn overlapping_talkers_keep_the_apps_lowered() {
        let t0 = Instant::now();
        let mut c = Controller::new(t0);
        c.set_settings(on(), t0);
        c.set_talking(true, false, t0);
        // The first talker stops while the second still talks: the input stays true.
        c.set_talking(true, false, t0 + ms(500));
        assert!((c.gain(t0 + ms(3000)) - 0.3).abs() < 1e-9);
        // A new talker during the release delay keeps the level without a rise.
        c.set_talking(false, false, t0 + ms(3000));
        c.set_talking(true, false, t0 + ms(3400));
        assert!((c.gain(t0 + ms(5000)) - 0.3).abs() < 1e-9);
    }

    #[test]
    fn a_new_talker_while_rising_lowers_from_the_current_level() {
        let t0 = Instant::now();
        let mut c = Controller::new(t0);
        c.set_settings(on(), t0);
        c.set_talking(true, false, t0);
        c.set_talking(false, false, t0 + ms(1000));
        let rising = t0 + ms(1000) + HOLD + ms(300);
        assert!((c.gain(rising) - 0.65).abs() < 1e-9);
        c.set_talking(true, false, rising);
        assert!((c.gain(rising + ms(50)) - 0.475).abs() < 1e-9, "no jump");
    }

    #[test]
    fn own_talking_counts_only_with_while_self() {
        let t0 = Instant::now();
        let mut c = Controller::new(t0);
        c.set_settings(on(), t0);
        c.set_talking(false, true, t0);
        assert_eq!(c.gain(t0 + ms(500)), 1.0);
        c.set_settings(
            DuckSettings {
                while_self: true,
                ..on()
            },
            t0 + ms(500),
        );
        assert!((c.gain(t0 + ms(1000)) - 0.3).abs() < 1e-9);
    }

    #[test]
    fn turning_it_off_rises_at_once_and_off_never_lowers() {
        let t0 = Instant::now();
        let mut c = Controller::new(t0);
        c.set_talking(true, true, t0);
        assert_eq!(c.gain(t0 + ms(500)), 1.0, "off by default");
        c.set_settings(on(), t0 + ms(500));
        assert!((c.gain(t0 + ms(1000)) - 0.3).abs() < 1e-9);
        c.set_settings(DuckSettings::default(), t0 + ms(1000));
        assert!(
            (c.gain(t0 + ms(1000) + FADE_UP) - 1.0).abs() < 1e-9,
            "no hold"
        );
    }

    #[test]
    fn a_new_level_is_faded_to() {
        let t0 = Instant::now();
        let mut c = Controller::new(t0);
        c.set_settings(on(), t0);
        c.set_talking(true, false, t0);
        assert!((c.gain(t0 + ms(500)) - 0.3).abs() < 1e-9);
        c.set_settings(DuckSettings { level: 0.6, ..on() }, t0 + ms(500));
        assert!(c.moving());
        assert!((c.gain(t0 + ms(2000)) - 0.6).abs() < 1e-9);
    }
}
