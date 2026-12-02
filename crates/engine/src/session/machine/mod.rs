//! Pure connection logic: the state machine of spec §7 with reconnect backoff, the
//! trust-on-first-use decision and the self mute/deafen rules. No I/O, so it is unit-tested.

mod drive;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mumcord_store::{OwnVoice, ServerId};

use super::types::{ConnState, EngineError, ErrorKind};

/// Failed reconnect attempts before giving up (FR-1.13).
pub const MAX_RECONNECT_ATTEMPTS: u32 = 10;

/// A connection that lasted this long after the login counts as working: a later loss starts
/// the reconnect attempts from the beginning. One that ends sooner keeps counting, so a server
/// that accepts the login and closes right away is not retried without end. Stock Mumble
/// servers do exactly that to a client whose certificate is banned, without a message.
pub const STABLE_AFTER: Duration = Duration::from_secs(10);

/// Wait before reconnect attempt `attempt` (1-based): quick first retries for short blips,
/// then capped so a returning server is found within half a minute.
pub fn backoff(attempt: u32) -> Duration {
    const STEPS: [u64; 5] = [1, 2, 4, 8, 15];
    let secs = STEPS
        .get(attempt.saturating_sub(1) as usize)
        .copied()
        .unwrap_or(30);
    Duration::from_secs(secs)
}

/// How a connection attempt failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Network trouble (unreachable, timeout, closed): worth retrying while reconnecting.
    Transient(EngineError),
    /// The server said no (password, name, certificate): retrying cannot help.
    Fatal(EngineError),
}

/// What the supervisor does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Retry(Duration),
    Stop,
}

/// The connection state machine. Every method returns the step to take; the new state is
/// in [`Machine::state`].
#[derive(Debug, Clone)]
pub struct Machine {
    state: ConnState,
    attempt: u32,
    /// Connections in a row that ended sooner than [`STABLE_AFTER`] after their login.
    short_lived: u32,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            state: ConnState::Disconnected { error: None },
            attempt: 0,
            short_lived: 0,
        }
    }
}

impl Machine {
    pub fn state(&self) -> &ConnState {
        &self.state
    }

    fn server_id(&self) -> Option<ServerId> {
        self.state.server_id()
    }

    pub fn connect(&mut self, server_id: ServerId) {
        self.attempt = 0;
        self.short_lived = 0;
        self.state = ConnState::Connecting { server_id };
    }

    /// ServerSync received. The attempts are only forgotten once the connection has proved
    /// itself, see [`Machine::lost`].
    pub fn synced(&mut self) {
        if let Some(server_id) = self.server_id() {
            self.state = ConnState::Connected { server_id };
        }
    }

    /// An established connection dropped unexpectedly, `survived` after its login.
    pub fn lost(&mut self, survived: Duration) -> Step {
        if survived >= STABLE_AFTER {
            self.attempt = 0;
            self.short_lived = 0;
        } else {
            self.short_lived += 1;
        }
        self.schedule_retry()
    }

    /// A connection attempt failed.
    pub fn failed(&mut self, failure: Failure) -> Step {
        match (&self.state, failure) {
            (ConnState::Reconnecting { .. }, Failure::Transient(_)) => self.schedule_retry(),
            (_, Failure::Transient(error) | Failure::Fatal(error)) => self.stop(Some(error)),
        }
    }

    fn schedule_retry(&mut self) -> Step {
        let Some(server_id) = self.server_id() else {
            return Step::Stop;
        };
        self.attempt += 1;
        if self.attempt > MAX_RECONNECT_ATTEMPTS {
            // Only what was observed: the server gives no reason for closing.
            let message = match self.short_lived {
                0 => format!("gave up after {MAX_RECONNECT_ATTEMPTS} reconnect attempts"),
                times => format!(
                    "gave up: the server closed the connection right after login, {times} times"
                ),
            };
            return self.stop(Some(EngineError::new(
                ErrorKind::ServerUnreachable,
                message,
            )));
        }
        let delay = backoff(self.attempt);
        self.state = ConnState::Reconnecting {
            server_id,
            attempt: self.attempt,
            max_attempts: MAX_RECONNECT_ATTEMPTS,
            next_retry_secs: delay.as_secs() as u32,
        };
        Step::Retry(delay)
    }

    fn stop(&mut self, error: Option<EngineError>) -> Step {
        self.attempt = 0;
        self.short_lived = 0;
        self.state = ConnState::Disconnected { error };
        Step::Stop
    }
}

/// Outcome of comparing the presented server certificate with the stored decision (FR-1.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertCheck {
    Trusted,
    /// First connection: ask the user.
    Unknown,
    /// A trusted server presented another certificate: blocking warning.
    Changed {
        previous: String,
    },
}

pub fn check_cert(stored: Option<&str>, presented: &str) -> CertCheck {
    match stored {
        Some(s) if s.eq_ignore_ascii_case(presented) => CertCheck::Trusted,
        Some(s) => CertCheck::Changed {
            previous: s.to_owned(),
        },
        None => CertCheck::Unknown,
    }
}

/// SHA-256 fingerprint as shown to users: upper-case hex pairs separated by colons.
pub fn format_fingerprint(sha256_hex: &str) -> String {
    sha256_hex
        .as_bytes()
        .chunks(2)
        .map(|pair| String::from_utf8_lossy(pair).to_ascii_uppercase())
        .collect::<Vec<_>>()
        .join(":")
}

/// Own mute/deafen state (FR-1.22): deafen implies mute, undeafen restores the previous mute
/// state, and unmuting while deafened also undeafens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SelfVoice {
    pub mute: bool,
    pub deaf: bool,
    mute_before_deaf: bool,
    /// Forced mute/deafen of a fresh connect (QA.2); not the user's own choice.
    read_only: bool,
}

impl SelfVoice {
    pub fn set_mute(&mut self, mute: bool) {
        if !mute && self.deaf {
            self.set_deaf(false);
        }
        self.mute = mute;
    }

    pub fn set_deaf(&mut self, deaf: bool) {
        if deaf == self.deaf {
            return;
        }
        if deaf {
            self.mute_before_deaf = self.mute;
            self.mute = true;
        } else {
            self.mute = self.mute_before_deaf;
            self.read_only = false;
        }
        self.deaf = deaf;
    }

    /// Fresh connect: read along only. Undeafening later leaves the microphone on.
    pub fn read_only() -> Self {
        Self {
            mute: true,
            deaf: true,
            mute_before_deaf: false,
            read_only: true,
        }
    }

    /// Explicit join of a channel: leaves read-only and restores the user's last own
    /// mute/deafen choice (QA.7).
    pub fn join(&mut self, own: OwnVoice) {
        *self = Self {
            mute: own.mute || own.deaf,
            deaf: own.deaf,
            mute_before_deaf: own.deaf && own.mute,
            read_only: false,
        };
    }

    /// The user's own choice to remember, or `None` while the state is the forced read-only one.
    pub fn own(&self) -> Option<OwnVoice> {
        (!self.read_only).then_some(OwnVoice {
            mute: if self.deaf {
                self.mute_before_deaf
            } else {
                self.mute
            },
            deaf: self.deaf,
        })
    }
}

/// A request to reconnect at once: the supervisor skips its wait before the next attempt, and a
/// running connection is dropped (its socket may be dead after a network change).
#[derive(Default)]
pub(crate) struct ReconnectNow {
    requested: AtomicBool,
    notify: tokio::sync::Notify,
}

impl ReconnectNow {
    pub(crate) fn request(&self) {
        self.requested.store(true, Ordering::SeqCst);
        self.notify.notify_one();
    }

    /// Takes a pending request.
    pub(crate) fn take(&self) -> bool {
        self.requested.swap(false, Ordering::SeqCst)
    }

    /// Resolves at the next request. A wake-up left over from a request that was already taken
    /// is ignored.
    pub(crate) async fn requested(&self) {
        loop {
            self.notify.notified().await;
            if self.take() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_reconnect_request_wakes_once_and_a_taken_one_is_not_seen_again() {
        let wake = ReconnectNow::default();
        assert!(!wake.take());
        // Asked while nothing waits: the next wait ends at once.
        wake.request();
        tokio::time::timeout(Duration::from_secs(1), wake.requested())
            .await
            .expect("the request wakes the waiter");
        assert!(!wake.take(), "answered once");
        // Asked and taken before anyone waited (an attempt answered it): the left-over wake-up
        // must not end the next connection.
        wake.request();
        assert!(wake.take());
        assert!(
            tokio::time::timeout(Duration::from_millis(50), wake.requested())
                .await
                .is_err(),
            "a taken request does not wake anyone"
        );
    }

    fn unreachable() -> Failure {
        Failure::Transient(EngineError::new(ErrorKind::ServerUnreachable, "refused"))
    }

    #[test]
    fn backoff_grows_and_is_capped() {
        let secs: Vec<u64> = (1..=MAX_RECONNECT_ATTEMPTS)
            .map(|a| backoff(a).as_secs())
            .collect();
        assert_eq!(secs, [1, 2, 4, 8, 15, 30, 30, 30, 30, 30]);
    }

    #[test]
    fn connect_and_sync() {
        let mut m = Machine::default();
        m.connect(7);
        assert_eq!(m.state(), &ConnState::Connecting { server_id: 7 });
        m.synced();
        assert_eq!(m.state(), &ConnState::Connected { server_id: 7 });
    }

    #[test]
    fn first_attempt_failure_does_not_retry() {
        let mut m = Machine::default();
        m.connect(1);
        assert_eq!(m.failed(unreachable()), Step::Stop);
        assert!(matches!(
            m.state(),
            ConnState::Disconnected { error: Some(e) } if e.kind == ErrorKind::ServerUnreachable
        ));
    }

    #[test]
    fn lost_connection_retries_with_backoff_and_recovers() {
        let mut m = Machine::default();
        m.connect(1);
        m.synced();
        assert_eq!(m.lost(STABLE_AFTER), Step::Retry(Duration::from_secs(1)));
        assert_eq!(
            m.state(),
            &ConnState::Reconnecting {
                server_id: 1,
                attempt: 1,
                max_attempts: MAX_RECONNECT_ATTEMPTS,
                next_retry_secs: 1
            }
        );
        assert_eq!(m.failed(unreachable()), Step::Retry(Duration::from_secs(2)));
        m.synced();
        assert_eq!(m.state(), &ConnState::Connected { server_id: 1 });
        // A later loss starts counting from 1 again.
        assert_eq!(m.lost(STABLE_AFTER), Step::Retry(Duration::from_secs(1)));
    }

    #[test]
    fn a_server_that_closes_right_after_every_login_is_given_up() {
        let mut m = Machine::default();
        m.connect(1);
        let mut logins = 0;
        loop {
            m.synced();
            logins += 1;
            if m.lost(Duration::from_millis(20)) == Step::Stop {
                break;
            }
        }
        assert_eq!(logins, MAX_RECONNECT_ATTEMPTS + 1);
        assert!(matches!(
            m.state(),
            ConnState::Disconnected { error: Some(e) }
                if e.kind == ErrorKind::ServerUnreachable
                    && e.message.contains("right after login, 11 times")
        ));
    }

    #[test]
    fn a_connection_that_held_starts_the_attempts_anew() {
        let mut m = Machine::default();
        m.connect(1);
        m.synced();
        for _ in 0..3 {
            m.lost(Duration::from_secs(1));
            m.synced();
        }
        // Minutes later the network drops: the earlier short connections no longer count.
        assert_eq!(
            m.lost(Duration::from_secs(300)),
            Step::Retry(Duration::from_secs(1))
        );
        let mut step = Step::Retry(Duration::ZERO);
        while let Step::Retry(_) = step {
            step = m.failed(unreachable());
        }
        assert!(matches!(
            m.state(),
            ConnState::Disconnected { error: Some(e) } if e.message.contains("reconnect attempts")
        ));
    }

    #[test]
    fn gives_up_after_max_attempts() {
        let mut m = Machine::default();
        m.connect(1);
        m.synced();
        let mut step = m.lost(STABLE_AFTER);
        let mut retries = 1;
        while let Step::Retry(_) = step {
            step = m.failed(unreachable());
            retries += 1;
        }
        assert_eq!(retries, MAX_RECONNECT_ATTEMPTS + 1);
        assert!(matches!(
            m.state(),
            ConnState::Disconnected { error: Some(e) } if e.message.contains("gave up")
        ));
    }

    #[test]
    fn fatal_failure_while_reconnecting_stops() {
        let mut m = Machine::default();
        m.connect(1);
        m.synced();
        m.lost(STABLE_AFTER);
        let wrong = EngineError::new(ErrorKind::WrongPassword, "rejected");
        assert_eq!(m.failed(Failure::Fatal(wrong.clone())), Step::Stop);
        assert_eq!(m.state(), &ConnState::Disconnected { error: Some(wrong) });
    }

    #[test]
    fn tofu_decisions() {
        assert_eq!(check_cert(None, "AA:BB"), CertCheck::Unknown);
        assert_eq!(check_cert(Some("aa:bb"), "AA:BB"), CertCheck::Trusted);
        assert_eq!(
            check_cert(Some("AA:BB"), "CC:DD"),
            CertCheck::Changed {
                previous: "AA:BB".into()
            }
        );
    }

    #[test]
    fn fingerprint_format() {
        assert_eq!(format_fingerprint("0a1bff"), "0A:1B:FF");
    }

    #[test]
    fn deafen_implies_mute_and_restores() {
        let mut v = SelfVoice::default();
        v.set_deaf(true);
        assert!(v.mute && v.deaf);
        v.set_deaf(false);
        assert!(!v.mute && !v.deaf);

        v.set_mute(true);
        v.set_deaf(true);
        v.set_deaf(false);
        assert!(v.mute && !v.deaf, "previous mute state restored");
    }

    #[test]
    fn read_only_until_join() {
        let mut v = SelfVoice::read_only();
        assert!(v.mute && v.deaf);
        assert_eq!(v.own(), None, "the forced state is not the user's choice");
        v.join(OwnVoice::default());
        assert!(!v.mute && !v.deaf);

        let mut v = SelfVoice::read_only();
        v.set_deaf(false);
        assert!(
            !v.mute && !v.deaf,
            "undeafening read-only turns the microphone on"
        );
        assert_eq!(v.own(), Some(OwnVoice::default()));
    }

    #[test]
    fn join_restores_the_last_own_choice() {
        let muted = OwnVoice {
            mute: true,
            deaf: false,
        };
        let mut v = SelfVoice::read_only();
        v.join(muted);
        assert!(v.mute && !v.deaf, "muted before, still muted, not deafened");
        assert_eq!(v.own(), Some(muted));

        let both = OwnVoice {
            mute: true,
            deaf: true,
        };
        let mut v = SelfVoice::read_only();
        v.join(both);
        assert!(v.mute && v.deaf);
        assert_eq!(v.own(), Some(both));
        v.set_deaf(false);
        assert!(v.mute && !v.deaf, "the mute under the deafen comes back");

        let mut v = SelfVoice::read_only();
        v.join(OwnVoice {
            mute: false,
            deaf: true,
        });
        v.set_deaf(false);
        assert!(!v.mute && !v.deaf);
    }

    #[test]
    fn own_choice_follows_toggles_while_joined() {
        let mut v = SelfVoice::default();
        v.set_mute(true);
        v.set_deaf(true);
        assert_eq!(
            v.own(),
            Some(OwnVoice {
                mute: true,
                deaf: true
            })
        );
        v.set_mute(false);
        assert_eq!(v.own(), Some(OwnVoice::default()));
    }

    #[test]
    fn unmute_while_deafened_undeafens() {
        let mut v = SelfVoice::default();
        v.set_deaf(true);
        v.set_mute(false);
        assert!(!v.mute && !v.deaf);
    }
}
