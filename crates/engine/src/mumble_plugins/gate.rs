//! The rules every phase B request of a Mumble plugin passes before Mumcord acts on it
//! (spec 19, FR-19.40 … FR-19.48): the plugin's permission switches, the rate limits and the
//! checks of plugin data. Everything here is plain logic so that it is tested on its own; the
//! manager applies it on the Mumcord side, whatever the helper claims to have checked already.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use mumcord_mumble_plugins::protocol::{
    ApiError, ApiRequest, MAX_DATA_BYTES, MAX_DATA_ID_BYTES, MAX_DATA_USERS,
};

use crate::session::lock;

/// Requests per second a plugin may make with "Act for me" (FR-19.41).
pub(crate) const ACTIONS_PER_SECOND: f64 = 10.0;
/// Plugin messages per second a plugin may send, and how many at once (FR-19.46).
pub(crate) const MESSAGES_PER_SECOND: f64 = 1.0;
pub(crate) const MESSAGE_BURST: f64 = 5.0;

/// The per-plugin switches of phases B and C (section 3). Off unless the user turned them on.
#[derive(Debug, Default)]
pub(crate) struct Permissions {
    pub act: AtomicBool,
    pub messages: AtomicBool,
    pub keyboard: AtomicBool,
    pub positional: AtomicBool,
    pub audio: AtomicBool,
}

/// One switch of [`Permissions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MumblePluginPermission {
    Act,
    Messages,
    Keyboard,
    Positional,
    /// "Audio access" (phase C).
    Audio,
}

impl Permissions {
    pub(crate) fn new(switches: &mumcord_store::MumblePluginPermissions) -> Self {
        Self {
            act: AtomicBool::new(switches.act),
            messages: AtomicBool::new(switches.messages),
            keyboard: AtomicBool::new(switches.keyboard),
            positional: AtomicBool::new(switches.positional),
            audio: AtomicBool::new(switches.audio),
        }
    }

    fn flag(&self, permission: MumblePluginPermission) -> &AtomicBool {
        match permission {
            MumblePluginPermission::Act => &self.act,
            MumblePluginPermission::Messages => &self.messages,
            MumblePluginPermission::Keyboard => &self.keyboard,
            MumblePluginPermission::Positional => &self.positional,
            MumblePluginPermission::Audio => &self.audio,
        }
    }

    pub(crate) fn get(&self, permission: MumblePluginPermission) -> bool {
        self.flag(permission).load(Ordering::Relaxed)
    }

    pub(crate) fn set(&self, permission: MumblePluginPermission, on: bool) {
        self.flag(permission).store(on, Ordering::Relaxed);
    }
}

/// A token bucket: `rate` requests per second on average, `burst` at once.
#[derive(Debug)]
pub(crate) struct RateLimit {
    rate: f64,
    burst: f64,
    state: Mutex<(f64, Option<Instant>)>,
}

impl RateLimit {
    pub(crate) fn new(rate: f64, burst: f64) -> Self {
        Self {
            rate,
            burst,
            state: Mutex::new((burst, None)),
        }
    }

    /// Takes one token if there is one.
    pub(crate) fn allow(&self, now: Instant) -> bool {
        let mut state = lock(&self.state);
        let (tokens, last) = &mut *state;
        if let Some(last) = *last {
            let earned = now.saturating_duration_since(last).as_secs_f64() * self.rate;
            *tokens = (*tokens + earned).min(self.burst);
        }
        *last = Some(now);
        if *tokens >= 1.0 {
            *tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// What a request needs before Mumcord answers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Need {
    /// Read-only (phase A) or reading a setting: always answered.
    Nothing,
    /// An action or a changed setting: "Act for me" and its rate limit.
    Act,
    /// Plugin data: "Plugin messages", the data checks and their rate limit.
    Messages,
    /// `playSample`: no switch (section 3).
    Sample,
}

pub(crate) fn need(request: &ApiRequest) -> Need {
    use ApiRequest as R;
    match request {
        R::RequestLocalUserTransmissionMode { .. }
        | R::RequestUserMove { .. }
        | R::RequestMicrophoneActivationOverwrite { .. }
        | R::RequestLocalMute { .. }
        | R::RequestLocalUserMute { .. }
        | R::RequestLocalUserDeaf { .. }
        | R::RequestSetLocalUserComment { .. }
        | R::SetMumbleSetting { .. } => Need::Act,
        R::SendData { .. } => Need::Messages,
        R::PlaySample { .. } => Need::Sample,
        _ => Need::Nothing,
    }
}

/// Whether a plugin data id is one of Mumcord's own (FR-19.44, FR-19.45): starts with
/// `mumcord.` after trimming, in any letter case.
pub(crate) fn is_mumcord_id(data_id: &str) -> bool {
    const PREFIX: &[u8] = b"mumcord.";
    data_id
        .trim()
        .as_bytes()
        .get(..PREFIX.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(PREFIX))
}

/// The checks of `sendData` that do not depend on time (FR-19.43, FR-19.44).
pub(crate) fn check_data(users: &[u32], data: &[u8], data_id: &str) -> Result<(), ApiError> {
    if data.len() > MAX_DATA_BYTES {
        return Err(ApiError::DataTooBig);
    }
    if data_id.len() > MAX_DATA_ID_BYTES {
        return Err(ApiError::DataIdTooLong);
    }
    if is_mumcord_id(data_id) || data_id.trim().is_empty() {
        return Err(ApiError::Generic);
    }
    if users.is_empty() || users.len() > MAX_DATA_USERS {
        return Err(ApiError::Generic);
    }
    Ok(())
}

/// How often a running plugin is asked whether it has an update (FR-19.57).
pub(crate) const UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// Longest update address that is shown (FR-19.57).
pub(crate) const MAX_UPDATE_URL_CHARS: usize = 500;

/// The update address a plugin reported, if it may be shown: `https://`, at most 500
/// characters, no spaces or control characters.
pub(crate) fn update_url(url: Option<&str>) -> Option<String> {
    let url = url?.trim();
    let shown = url.len() > "https://".len()
        && url
            .get(..8)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
        && url.chars().count() <= MAX_UPDATE_URL_CHARS
        && !url.chars().any(|c| c.is_control() || c.is_whitespace());
    shown.then(|| url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mumcord_ids_are_recognised_in_any_case_and_after_trimming() {
        for id in [
            "mumcord.hello",
            "MUMCORD.p.dice",
            "  Mumcord.screen",
            "mumcord.",
        ] {
            assert!(is_mumcord_id(id), "{id}");
        }
        for id in [
            "mumcord",
            "mumcordx.hello",
            "radio.mumcord.hello",
            "",
            "mümcord.",
        ] {
            assert!(!is_mumcord_id(id), "{id}");
        }
    }

    #[test]
    fn data_checks_follow_upstream_limits_and_block_mumcord_ids() {
        assert_eq!(check_data(&[1], &[0; 1024], "radio"), Ok(()));
        assert_eq!(
            check_data(&[1], &[0; 1025], "radio"),
            Err(ApiError::DataTooBig)
        );
        assert_eq!(
            check_data(&[1], b"x", &"a".repeat(101)),
            Err(ApiError::DataIdTooLong)
        );
        assert_eq!(check_data(&[1], b"x", &"a".repeat(100)), Ok(()));
        assert_eq!(
            check_data(&[1], b"x", "mumcord.hello"),
            Err(ApiError::Generic)
        );
        assert_eq!(
            check_data(&[1], b"x", " MUMCORD.p.dice"),
            Err(ApiError::Generic)
        );
        assert_eq!(check_data(&[], b"x", "radio"), Err(ApiError::Generic));
        assert_eq!(check_data(&[1], b"x", " "), Err(ApiError::Generic));
    }

    #[test]
    fn message_limit_allows_a_burst_of_five_then_one_per_second() {
        let limit = RateLimit::new(MESSAGES_PER_SECOND, MESSAGE_BURST);
        let start = Instant::now();
        let sent = (0..20).filter(|_| limit.allow(start)).count();
        assert_eq!(sent, 5);
        assert!(!limit.allow(start + Duration::from_millis(900)));
        assert!(limit.allow(start + Duration::from_millis(1000)));
        assert!(!limit.allow(start + Duration::from_millis(1500)));
        let later = start + Duration::from_secs(60);
        assert_eq!((0..20).filter(|_| limit.allow(later)).count(), 5);
    }

    #[test]
    fn action_limit_allows_ten_per_second() {
        let limit = RateLimit::new(ACTIONS_PER_SECOND, ACTIONS_PER_SECOND);
        let start = Instant::now();
        assert_eq!((0..30).filter(|_| limit.allow(start)).count(), 10);
        assert!(limit.allow(start + Duration::from_millis(100)));
    }

    #[test]
    fn requests_are_sorted_by_what_they_need() {
        assert_eq!(need(&ApiRequest::IsLocalUserMuted), Need::Nothing);
        assert_eq!(
            need(&ApiRequest::RequestLocalUserMute { muted: true }),
            Need::Act
        );
        assert_eq!(
            need(&ApiRequest::SendData {
                connection: 1,
                users: vec![1],
                data: vec![],
                data_id: "x".into()
            }),
            Need::Messages
        );
    }

    #[test]
    fn only_short_https_update_addresses_are_shown() {
        assert_eq!(
            update_url(Some("https://example.org/p.zip")).as_deref(),
            Some("https://example.org/p.zip")
        );
        assert_eq!(update_url(Some("http://example.org/p.zip")), None);
        assert_eq!(update_url(Some("javascript:alert(1)")), None);
        assert_eq!(update_url(Some("https://")), None);
        assert_eq!(update_url(Some("https://a b")), None);
        let long = format!("https://{}", "a".repeat(493));
        assert_eq!(long.chars().count(), 501);
        assert_eq!(update_url(Some(&long)), None);
        assert!(update_url(Some(&long[..500])).is_some());
        assert_eq!(update_url(None), None);
    }
}
