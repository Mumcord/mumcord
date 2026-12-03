//! The decisions of remote control, free of I/O so they can be tested directly: which commands
//! open the microphone, the rate limits, the safety limit of a remote push-to-talk hold and the
//! log and notice throttles (FR-23.7 – FR-23.9, FR-23.11, FR-23.29, FR-23.37).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use mumcord_engine::OwnMuteState;

use super::protocol::Command;

/// A change of the own mute or deafen state a command asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceChange {
    Mute(bool),
    Deaf(bool),
}

impl VoiceChange {
    /// Unmuting and undeafening (which can unmute too) make the user audible (FR-23.8).
    pub fn opens(self) -> bool {
        matches!(self, Self::Mute(false) | Self::Deaf(false))
    }

    /// The state after this change, as far as it can be known: undeafening restores an earlier
    /// mute the caller cannot see, so it is assumed to stay muted. Only used to aim the next
    /// toggle; permissions are decided on the explicit change, never on this guess.
    pub fn applied_to(self, state: OwnMuteState) -> OwnMuteState {
        match self {
            Self::Mute(false) => OwnMuteState::default(),
            Self::Mute(true) => OwnMuteState {
                muted: true,
                ..state
            },
            Self::Deaf(true) => OwnMuteState {
                muted: true,
                deafened: true,
            },
            Self::Deaf(false) => OwnMuteState {
                muted: state.muted,
                deafened: false,
            },
        }
    }
}

/// The mute or deafen change `command` stands for in `state`; `None` for other commands.
pub fn voice_change(command: Command, state: OwnMuteState) -> Option<VoiceChange> {
    Some(match command {
        Command::Mute => VoiceChange::Mute(true),
        Command::Unmute => VoiceChange::Mute(false),
        Command::ToggleMute => VoiceChange::Mute(!state.muted),
        Command::Deaf => VoiceChange::Deaf(true),
        Command::Undeaf => VoiceChange::Deaf(false),
        Command::ToggleDeaf => VoiceChange::Deaf(!state.deafened),
        _ => return None,
    })
}

/// Whether `command` needs "Allow remote commands to open the microphone" in `state`. A toggle
/// needs it only in the opening direction (FR-23.8).
pub fn needs_microphone(command: Command, state: OwnMuteState) -> bool {
    match command {
        Command::StartTalking => true,
        _ => voice_change(command, state).is_some_and(VoiceChange::opens),
    }
}

/// At most [`RateLimit::PER_SECOND`] commands per second in total; closing commands always pass
/// (FR-23.9).
#[derive(Debug, Default)]
pub struct RateLimit {
    recent: VecDeque<Instant>,
}

impl RateLimit {
    pub const PER_SECOND: usize = 100;
    const WINDOW: Duration = Duration::from_secs(1);

    /// Counts the command and says whether it may run.
    pub fn admit(&mut self, now: Instant, only_closes: bool) -> bool {
        while self
            .recent
            .front()
            .is_some_and(|&t| now.saturating_duration_since(t) >= Self::WINDOW)
        {
            self.recent.pop_front();
        }
        if self.recent.len() < Self::PER_SECOND {
            self.recent.push_back(now);
            return true;
        }
        only_closes
    }
}

/// Mute and deafen changes reach the Mumble server at most 4 times per second; faster ones
/// wait and collapse into the last one (FR-23.9).
#[derive(Debug, Default)]
pub struct ServerPace {
    last: Option<Instant>,
}

impl ServerPace {
    pub const SPACING: Duration = Duration::from_millis(250);

    /// When the next change may be sent: now, or a little later.
    pub fn next_slot(&self, now: Instant) -> Instant {
        self.last
            .map_or(now, |last| (last + Self::SPACING).max(now))
    }

    pub fn sent(&mut self, at: Instant) {
        self.last = Some(at);
    }
}

/// The safety limit choices of the settings, in seconds (FR-23.29). There is no "never".
pub const TALK_LIMITS_SECS: [u32; 5] = [30, 60, 120, 300, 600];

/// The default limit: 2 minutes.
pub const DEFAULT_TALK_LIMIT_SECS: u32 = 120;

/// The time after which a remote hold ends by itself. A stored value outside the choices
/// counts as the default. `override_ms` (tests) can only shorten it, never extend it.
pub fn talk_limit(stored_secs: u32, override_ms: Option<u64>) -> Duration {
    let secs = if TALK_LIMITS_SECS.contains(&stored_secs) {
        stored_secs
    } else {
        DEFAULT_TALK_LIMIT_SECS
    };
    let configured = Duration::from_secs(u64::from(secs));
    override_ms
        .map(Duration::from_millis)
        .filter(|d| !d.is_zero())
        .map_or(configured, |d| d.min(configured))
}

/// A push-to-talk hold by remote command (FR-23.26 – FR-23.31).
#[derive(Debug, Default)]
pub struct Hold {
    until: Option<Instant>,
    /// Changes on every start, so the timer of an earlier start cannot end a later hold.
    generation: u64,
}

impl Hold {
    pub fn held(&self) -> bool {
        self.until.is_some()
    }

    /// Starts the hold, or restarts the limit of a running one; returns the generation the
    /// safety timer has to present to end it.
    pub fn start(&mut self, now: Instant, limit: Duration) -> u64 {
        self.generation += 1;
        self.until = Some(now + limit);
        self.generation
    }

    /// Ends the hold; `true` if one was held.
    pub fn stop(&mut self) -> bool {
        self.until.take().is_some()
    }

    /// The safety timer of `generation` fired: ends the hold if it is still that one and its
    /// time is up. `true` when the timer ended it.
    pub fn expire(&mut self, generation: u64, now: Instant) -> bool {
        match self.until {
            Some(until) if generation == self.generation && now >= until => {
                self.until = None;
                true
            }
            _ => false,
        }
    }
}

/// Lets something through at most once per `interval` (notices, repeated log lines).
#[derive(Debug)]
pub struct Once {
    interval: Duration,
    last: Option<Instant>,
}

impl Once {
    pub const fn every(interval: Duration) -> Self {
        Self {
            interval,
            last: None,
        }
    }

    pub fn pass(&mut self, now: Instant) -> bool {
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < self.interval)
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MUTED: OwnMuteState = OwnMuteState {
        muted: true,
        deafened: false,
    };
    const DEAF: OwnMuteState = OwnMuteState {
        muted: true,
        deafened: true,
    };
    const OPEN: OwnMuteState = OwnMuteState {
        muted: false,
        deafened: false,
    };

    #[test]
    fn only_opening_commands_need_the_microphone_permission() {
        for state in [OPEN, MUTED, DEAF] {
            for command in [
                Command::Mute,
                Command::Deaf,
                Command::StopTalking,
                Command::Show,
                Command::Hide,
                Command::ToggleWindow,
                Command::Open,
            ] {
                assert!(!needs_microphone(command, state), "{command:?} {state:?}");
            }
            for command in [Command::Unmute, Command::Undeaf, Command::StartTalking] {
                assert!(needs_microphone(command, state), "{command:?} {state:?}");
            }
        }
    }

    #[test]
    fn toggles_need_the_permission_only_in_the_opening_direction() {
        assert!(!needs_microphone(Command::ToggleMute, OPEN), "mutes");
        assert!(needs_microphone(Command::ToggleMute, MUTED), "unmutes");
        assert!(
            needs_microphone(Command::ToggleMute, DEAF),
            "unmutes and undeafens"
        );
        assert!(!needs_microphone(Command::ToggleDeaf, OPEN), "deafens");
        assert!(!needs_microphone(Command::ToggleDeaf, MUTED), "deafens");
        assert!(needs_microphone(Command::ToggleDeaf, DEAF), "undeafens");
    }

    #[test]
    fn a_toggle_aims_at_the_state_after_the_previous_change() {
        let after = VoiceChange::Mute(true).applied_to(OPEN);
        assert_eq!(after, MUTED);
        assert_eq!(
            voice_change(Command::ToggleMute, after),
            Some(VoiceChange::Mute(false))
        );
        assert_eq!(VoiceChange::Deaf(true).applied_to(OPEN), DEAF);
        assert_eq!(VoiceChange::Mute(false).applied_to(DEAF), OPEN);
        assert_eq!(VoiceChange::Deaf(false).applied_to(DEAF), MUTED);
    }

    #[test]
    fn the_rate_limit_refuses_the_101st_command_but_never_a_closing_one() {
        let start = Instant::now();
        let mut limit = RateLimit::default();
        for _ in 0..RateLimit::PER_SECOND {
            assert!(limit.admit(start, false));
        }
        assert!(!limit.admit(start, false), "busy");
        assert!(limit.admit(start, true), "mute, deaf and stoptalking pass");
        assert!(
            !limit.admit(start + Duration::from_millis(999), false),
            "still the same second"
        );
        assert!(
            limit.admit(start + Duration::from_secs(1), false),
            "a second later there is room again"
        );
    }

    #[test]
    fn server_changes_are_spaced_to_four_per_second() {
        let start = Instant::now();
        let mut pace = ServerPace::default();
        assert_eq!(
            pace.next_slot(start),
            start,
            "the first change goes at once"
        );
        pace.sent(start);
        let soon = start + Duration::from_millis(100);
        assert_eq!(pace.next_slot(soon), start + ServerPace::SPACING);
        let later = start + Duration::from_millis(400);
        assert_eq!(pace.next_slot(later), later);
    }

    #[test]
    fn the_talk_limit_follows_the_setting_and_can_only_be_shortened() {
        assert_eq!(talk_limit(120, None), Duration::from_secs(120));
        assert_eq!(talk_limit(30, None), Duration::from_secs(30));
        assert_eq!(talk_limit(600, None), Duration::from_secs(600));
        assert_eq!(talk_limit(0, None), Duration::from_secs(120), "no never");
        assert_eq!(talk_limit(7, None), Duration::from_secs(120));
        assert_eq!(
            talk_limit(120, Some(1500)),
            Duration::from_millis(1500),
            "shortened for tests"
        );
        assert_eq!(
            talk_limit(30, Some(3_600_000)),
            Duration::from_secs(30),
            "never extended"
        );
        assert_eq!(talk_limit(30, Some(0)), Duration::from_secs(30));
    }

    #[test]
    fn a_hold_ends_by_itself_after_the_limit() {
        let start = Instant::now();
        let limit = Duration::from_secs(2);
        let mut hold = Hold::default();
        let generation = hold.start(start, limit);
        assert!(hold.held());
        assert!(!hold.expire(generation, start + Duration::from_secs(1)));
        assert!(hold.held());
        assert!(hold.expire(generation, start + limit));
        assert!(!hold.held());
        assert!(!hold.stop(), "nothing left to stop");
    }

    #[test]
    fn a_new_start_restarts_the_limit_and_outlives_the_old_timer() {
        let start = Instant::now();
        let limit = Duration::from_secs(2);
        let mut hold = Hold::default();
        let first = hold.start(start, limit);
        let second = hold.start(start + Duration::from_secs(1), limit);
        assert!(
            !hold.expire(first, start + limit),
            "the first timer must not end the renewed hold"
        );
        assert!(hold.held());
        assert!(!hold.expire(second, start + limit));
        assert!(hold.expire(second, start + Duration::from_secs(3)));
    }

    #[test]
    fn a_stopped_hold_is_not_ended_again_by_its_timer() {
        let start = Instant::now();
        let mut hold = Hold::default();
        let generation = hold.start(start, Duration::from_secs(1));
        assert!(hold.stop());
        assert!(!hold.expire(generation, start + Duration::from_secs(5)));
    }

    #[test]
    fn once_lets_one_through_per_interval() {
        let start = Instant::now();
        let mut once = Once::every(Duration::from_secs(10));
        assert!(once.pass(start));
        assert!(!once.pass(start + Duration::from_secs(9)));
        assert!(once.pass(start + Duration::from_secs(10)));
    }
}
