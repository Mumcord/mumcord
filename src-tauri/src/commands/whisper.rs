//! Whisper and shout (issue #67): saved targets, their hold-to-talk keys, starting and stopping
//! a whisper, and the "whispers to you" marks. Targets and keys are global for all servers and
//! none exist by default (Q1.7); they are looked up on the server the user talks on.

use std::sync::{Mutex, MutexGuard, PoisonError};

use mumcord_engine::Engine;
use mumcord_engine::store;
use mumcord_engine::whisper::WhisperDenied;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_specta::Event;

use super::types::{ApiError, ApiResult, ErrorCode, ServerId, SessionId};
use crate::ptt;

/// Most saved targets; Mumble itself offers 30 voice target ids.
const MAX_TARGETS: usize = 30;
const MAX_NAME_CHARS: usize = 64;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct WhisperTarget {
    pub id: String,
    /// Plain text, chosen by the user.
    pub name: String,
    pub receivers: WhisperReceivers,
    /// Hold-to-talk key in the push-to-talk key format, e.g. `"F9"` or `"Ctrl+W"`.
    pub hotkey: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WhisperReceivers {
    /// People by name: a whisper.
    People { names: Vec<String> },
    /// Everyone in the channel at `path` below the root: a shout.
    #[serde(rename_all = "camelCase")]
    Channel {
        path: Vec<String>,
        children: bool,
        links: bool,
        /// Only members of this ACL group.
        group: Option<String>,
    },
}

/// Why whisper keys cannot work in this session.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum WhisperKeysUnavailable {
    /// Native Wayland without the global-shortcuts portal; the X11 compatibility mode offers
    /// the keys.
    WaylandPortal,
}

/// The saved targets and whether their keys work.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub struct WhisperSetup {
    pub targets: Vec<WhisperTarget>,
    /// Set when no whisper key can work in this session.
    pub keys_unavailable: Option<WhisperKeysUnavailable>,
    /// Targets whose key could not be registered (e.g. another app holds it).
    pub failed_keys: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum WhisperDeniedReason {
    NoVoiceServer,
    Muted,
    ServerMuted,
    NobodyHere,
    /// A saved name fits several people on the server; nothing is sent to any of them.
    AmbiguousName,
    ChannelNotFound,
    NoPermission,
    UnknownTarget,
}

/// The own whisper or shout.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum WhisperState {
    Idle,
    /// `held`: started by holding the target's key (released, it ends), else from the UI.
    #[serde(rename_all = "camelCase")]
    Active {
        target_id: String,
        held: bool,
    },
    /// The last start failed; `channel` names the channel without the Whisper permission.
    #[serde(rename_all = "camelCase")]
    Denied {
        target_id: String,
        reason: WhisperDeniedReason,
        channel: Option<String>,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum IncomingWhisperKind {
    /// The speaker's target names us.
    Whisper,
    /// The speaker's target is a channel we are in.
    Shout,
}

/// The own whisper started, stopped or was refused (also when started by its key).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct WhisperStateChanged {
    pub state: WhisperState,
}

/// A person started (`kind`) or stopped (`null`) whispering or shouting to us.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct IncomingWhisperChanged {
    pub server_id: ServerId,
    pub session: SessionId,
    pub kind: Option<IncomingWhisperKind>,
}

impl From<mumcord_engine::whisper::WhisperKind> for IncomingWhisperKind {
    fn from(kind: mumcord_engine::whisper::WhisperKind) -> Self {
        match kind {
            mumcord_engine::whisper::WhisperKind::Whisper => Self::Whisper,
            mumcord_engine::whisper::WhisperKind::Shout => Self::Shout,
        }
    }
}

impl From<&store::WhisperTarget> for WhisperTarget {
    fn from(t: &store::WhisperTarget) -> Self {
        Self {
            id: t.id.clone(),
            name: t.name.clone(),
            receivers: match &t.receivers {
                store::WhisperReceivers::People { names } => WhisperReceivers::People {
                    names: names.clone(),
                },
                store::WhisperReceivers::Channel {
                    path,
                    children,
                    links,
                    group,
                } => WhisperReceivers::Channel {
                    path: path.clone(),
                    children: *children,
                    links: *links,
                    group: group.clone(),
                },
            },
            hotkey: t.hotkey.clone(),
        }
    }
}

impl WhisperTarget {
    fn to_store(&self) -> store::WhisperTarget {
        let trimmed = |v: &[String]| -> Vec<String> {
            v.iter()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        };
        store::WhisperTarget {
            id: self.id.clone(),
            name: self.name.trim().to_owned(),
            receivers: match &self.receivers {
                WhisperReceivers::People { names } => store::WhisperReceivers::People {
                    names: trimmed(names),
                },
                WhisperReceivers::Channel {
                    path,
                    children,
                    links,
                    group,
                } => store::WhisperReceivers::Channel {
                    path: path.clone(),
                    children: *children,
                    links: *links,
                    group: group
                        .as_deref()
                        .map(str::trim)
                        .filter(|g| !g.is_empty())
                        .map(str::to_owned),
                },
            },
            hotkey: self.hotkey.clone().filter(|k| !k.is_empty()),
        }
    }
}

/// The target being held right now, if any.
static ACTIVE: Mutex<Option<String>> = Mutex::new(None);

fn active() -> MutexGuard<'static, Option<String>> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::InvalidInput, message)
}

/// Checks a list from the UI and returns it in store form, keys canonical.
fn validated(
    targets: &[WhisperTarget],
    ptt_key: Option<&str>,
    hotkeys: &[store::Hotkey],
) -> ApiResult<Vec<store::WhisperTarget>> {
    if targets.len() > MAX_TARGETS {
        return Err(invalid("too many whisper targets"));
    }
    let mut out: Vec<store::WhisperTarget> = Vec::with_capacity(targets.len());
    for target in targets {
        let mut t = target.to_store();
        if t.id.is_empty() || out.iter().any(|o| o.id == t.id) {
            return Err(invalid("whisper target ids must be unique"));
        }
        if t.name.is_empty() || t.name.chars().count() > MAX_NAME_CHARS {
            return Err(invalid("whisper target name must be 1 to 64 characters"));
        }
        let empty = match &t.receivers {
            store::WhisperReceivers::People { names } => names.is_empty(),
            store::WhisperReceivers::Channel { path, .. } => path.is_empty(),
        };
        if empty {
            return Err(invalid("whisper target has no receivers"));
        }
        if let Some(key) = &t.hotkey {
            let others: Vec<&str> = out.iter().filter_map(|o| o.hotkey.as_deref()).collect();
            let key = ptt::whisper::validate(key, ptt_key, hotkeys, &others)
                .map_err(|e| invalid(format!("whisper key: {e}")))?;
            t.hotkey = Some(key);
        }
        out.push(t);
    }
    Ok(out)
}

fn setup(settings: &store::Settings, failed_keys: Vec<String>) -> WhisperSetup {
    WhisperSetup {
        targets: settings.whisper_targets.iter().map(Into::into).collect(),
        keys_unavailable: ptt::whisper::unavailable(),
        failed_keys,
    }
}

/// Keys whose registration failed at the last (re)configuration.
static FAILED_KEYS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Registers the whisper keys of `settings`; at start-up and after every change.
pub fn configure_keys(app: &AppHandle, settings: &store::Settings) {
    let keys = target_keys(settings);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let failed = ptt::whisper::configure(&app, &keys).await;
        *FAILED_KEYS.lock().unwrap_or_else(PoisonError::into_inner) = failed;
    });
}

/// `(target id, key)` of every target that has a key.
fn target_keys(settings: &store::Settings) -> Vec<(String, String)> {
    settings
        .whisper_targets
        .iter()
        .filter_map(|t| Some((t.id.clone(), t.hotkey.clone()?)))
        .collect()
}

/// Connects the whisper keys to [`start`] and [`stop`]; called once at start-up.
pub fn install_key_handler(app: &AppHandle) {
    let app = app.clone();
    ptt::whisper::set_handler(move |target_id, pressed| {
        let engine = app.state::<Engine>();
        if pressed {
            start(&app, &engine, target_id, true);
        } else {
            stop(&app, &engine, Some(target_id));
        }
    });
}

/// Starts whispering to the saved target `target_id` and tells the UI.
fn start<R: Runtime>(
    app: &AppHandle<R>,
    engine: &Engine,
    target_id: &str,
    held: bool,
) -> WhisperState {
    let target = engine
        .settings()
        .ok()
        .and_then(|s| s.whisper_targets.into_iter().find(|t| t.id == target_id));
    let state = match target {
        None => WhisperState::Denied {
            target_id: target_id.to_owned(),
            reason: WhisperDeniedReason::UnknownTarget,
            channel: None,
        },
        Some(target) => match engine.whisper_start(&target.receivers) {
            Ok(()) => {
                *active() = Some(target.id.clone());
                WhisperState::Active {
                    target_id: target.id,
                    held,
                }
            }
            Err(denied) => {
                tracing::info!(reason = %denied, "whisper refused");
                denied_state(target.id, denied)
            }
        },
    };
    emit(app, state.clone());
    state
}

fn denied_state(target_id: String, denied: WhisperDenied) -> WhisperState {
    let (reason, channel) = match denied {
        WhisperDenied::NoVoiceServer => (WhisperDeniedReason::NoVoiceServer, None),
        WhisperDenied::Muted => (WhisperDeniedReason::Muted, None),
        WhisperDenied::ServerMuted => (WhisperDeniedReason::ServerMuted, None),
        WhisperDenied::NobodyHere => (WhisperDeniedReason::NobodyHere, None),
        WhisperDenied::AmbiguousName => (WhisperDeniedReason::AmbiguousName, None),
        WhisperDenied::ChannelNotFound => (WhisperDeniedReason::ChannelNotFound, None),
        WhisperDenied::NoPermission { channel } => {
            (WhisperDeniedReason::NoPermission, Some(channel))
        }
    };
    WhisperState::Denied {
        target_id,
        reason,
        channel,
    }
}

/// Ends the own whisper; with `only`, just when that target is the one being held, so
/// releasing one key never ends a whisper started by another key or the UI.
fn stop<R: Runtime>(app: &AppHandle<R>, engine: &Engine, only: Option<&str>) {
    {
        let mut active = active();
        if active.is_none() || only.is_some_and(|id| active.as_deref() != Some(id)) {
            return;
        }
        *active = None;
    }
    engine.whisper_stop();
    emit(app, WhisperState::Idle);
}

/// The engine ended the whisper itself: everyone it was bound to left, or voice left the
/// server. The banner goes away as after [`stop`].
pub fn on_engine_ended<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    if active().take().is_none() {
        return Ok(());
    }
    WhisperStateChanged {
        state: WhisperState::Idle,
    }
    .emit(app)
}

fn emit<R: Runtime>(app: &AppHandle<R>, state: WhisperState) {
    if let Err(e) = (WhisperStateChanged { state }).emit(app) {
        tracing::warn!(error = %e, "emitting the whisper state failed");
    }
}

/// The saved whisper targets and whether their keys work here.
#[tauri::command]
pub fn whisper_setup(engine: State<'_, Engine>) -> ApiResult<WhisperSetup> {
    let failed = FAILED_KEYS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    Ok(setup(&engine.settings()?, failed))
}

/// Replaces the saved targets (in the given order) and re-registers their keys. A key equal to
/// the push-to-talk key or another target's key is `invalidInput`.
#[tauri::command]
pub async fn whisper_targets_save(
    app: AppHandle,
    engine: State<'_, Engine>,
    targets: Vec<WhisperTarget>,
) -> ApiResult<WhisperSetup> {
    let stored = save_targets(&engine, &targets).await?;
    // A deleted or edited target must not keep whispering.
    stop(&app, &engine, None);
    configure_keys(&app, &stored);
    whisper_setup(engine)
}

/// Checks and stores the targets; returns the stored settings.
async fn save_targets(engine: &Engine, targets: &[WhisperTarget]) -> ApiResult<store::Settings> {
    let mut settings = engine.settings()?;
    settings.whisper_targets = validated(targets, settings.ptt_key.as_deref(), &settings.hotkeys)?;
    Ok(engine.update_settings(settings).await?)
}

/// Checks a key captured for a whisper target and returns its canonical form; `invalidInput`
/// if it is not a usable keyboard shortcut or is already the push-to-talk or another
/// target's key.
#[tauri::command]
pub fn whisper_key_check(
    engine: State<'_, Engine>,
    target_id: String,
    key: String,
) -> ApiResult<String> {
    let settings = engine.settings()?;
    let others: Vec<&str> = settings
        .whisper_targets
        .iter()
        .filter(|t| t.id != target_id)
        .filter_map(|t| t.hotkey.as_deref())
        .collect();
    ptt::whisper::validate(
        &key,
        settings.ptt_key.as_deref(),
        &settings.hotkeys,
        &others,
    )
    .map_err(|e| invalid(e.to_string()))
}

/// Starts whispering or shouting to a saved target from the UI; it lasts until
/// [`whisper_stop`]. A refusal comes back as `denied` with the reason.
#[tauri::command]
pub fn whisper_start(
    app: AppHandle,
    engine: State<'_, Engine>,
    target_id: String,
) -> ApiResult<WhisperState> {
    Ok(start(&app, &engine, &target_id, false))
}

/// Ends the own whisper or shout; talking goes back to the own channel.
#[tauri::command]
pub fn whisper_stop(app: AppHandle, engine: State<'_, Engine>) -> ApiResult<()> {
    stop(&app, &engine, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: &str, hotkey: Option<&str>) -> WhisperTarget {
        WhisperTarget {
            id: id.into(),
            name: format!(" {id} "),
            receivers: WhisperReceivers::Channel {
                path: vec!["Raid".into()],
                children: true,
                links: false,
                group: Some("  ".into()),
            },
            hotkey: hotkey.map(str::to_owned),
        }
    }

    #[test]
    fn saved_targets_are_trimmed_and_keys_canonical() {
        let saved = validated(&[target("a", Some("control+KeyQ"))], Some("F13"), &[]).expect("ok");
        assert_eq!(saved[0].name, "a");
        assert_eq!(saved[0].hotkey.as_deref(), Some("Ctrl+Q"));
        assert_eq!(
            saved[0].receivers,
            store::WhisperReceivers::Channel {
                path: vec!["Raid".into()],
                children: true,
                links: false,
                group: None,
            }
        );
        assert_eq!(
            WhisperTarget::from(&saved[0]).hotkey.as_deref(),
            Some("Ctrl+Q")
        );
    }

    #[test]
    fn conflicting_or_broken_targets_are_refused() {
        assert!(validated(&[target("a", Some("F13"))], Some("F13"), &[]).is_err());
        assert!(
            validated(
                &[target("a", Some("F9")), target("b", Some("F9"))],
                None,
                &[]
            )
            .is_err()
        );
        assert!(validated(&[target("a", None), target("a", None)], None, &[]).is_err());
        let mut empty = target("a", None);
        empty.receivers = WhisperReceivers::People {
            names: vec![" ".into()],
        };
        assert!(validated(&[empty], None, &[]).is_err());
        assert!(validated(&[target("a", None), target("b", None)], None, &[]).is_ok());
    }

    #[test]
    fn too_many_targets_or_bad_names_are_refused() {
        let many: Vec<WhisperTarget> = (0..=MAX_TARGETS)
            .map(|i| target(&i.to_string(), None))
            .collect();
        assert!(validated(&many, None, &[]).is_err());
        let mut unnamed = target("a", None);
        unnamed.name = "  ".into();
        assert!(validated(&[unnamed], None, &[]).is_err());
        let mut long = target("a", None);
        long.name = "x".repeat(MAX_NAME_CHARS + 1);
        assert!(validated(&[long], None, &[]).is_err());
    }

    #[test]
    fn denials_and_incoming_kinds_keep_their_reason() {
        use mumcord_engine::whisper::WhisperKind;
        for (denied, reason) in [
            (
                WhisperDenied::NoVoiceServer,
                WhisperDeniedReason::NoVoiceServer,
            ),
            (WhisperDenied::Muted, WhisperDeniedReason::Muted),
            (WhisperDenied::ServerMuted, WhisperDeniedReason::ServerMuted),
            (WhisperDenied::NobodyHere, WhisperDeniedReason::NobodyHere),
            (
                WhisperDenied::AmbiguousName,
                WhisperDeniedReason::AmbiguousName,
            ),
            (
                WhisperDenied::ChannelNotFound,
                WhisperDeniedReason::ChannelNotFound,
            ),
        ] {
            assert_eq!(
                denied_state("t".into(), denied),
                WhisperState::Denied {
                    target_id: "t".into(),
                    reason,
                    channel: None,
                }
            );
        }
        assert_eq!(
            denied_state(
                "t".into(),
                WhisperDenied::NoPermission {
                    channel: "Raid".into()
                }
            ),
            WhisperState::Denied {
                target_id: "t".into(),
                reason: WhisperDeniedReason::NoPermission,
                channel: Some("Raid".into()),
            }
        );
        assert_eq!(
            IncomingWhisperKind::from(WhisperKind::Whisper),
            IncomingWhisperKind::Whisper
        );
        assert_eq!(
            IncomingWhisperKind::from(WhisperKind::Shout),
            IncomingWhisperKind::Shout
        );
    }

    /// A test app whose whisper state events end up in the returned receiver.
    fn app_with_events() -> (
        crate::test_support::TestApp,
        std::sync::mpsc::Receiver<WhisperState>,
    ) {
        let t = crate::test_support::TestApp::new();
        tauri_specta::Builder::<tauri::test::MockRuntime>::new()
            .events(tauri_specta::collect_events![WhisperStateChanged])
            .mount_events(t.app.handle())
            .expect("events");
        let (tx, rx) = std::sync::mpsc::channel();
        WhisperStateChanged::listen_any(t.app.handle(), move |e| {
            let _ = tx.send(e.payload.state);
        });
        (t, rx)
    }

    fn next(rx: &std::sync::mpsc::Receiver<WhisperState>) -> WhisperState {
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .expect("whisper state event")
    }

    /// The whispering target is process-wide; tests that start or end whispers take turns.
    static WHISPERING: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn whispering_needs_a_saved_target_and_a_voice_server() {
        let _turn = WHISPERING.lock().unwrap_or_else(PoisonError::into_inner);
        let (t, rx) = app_with_events();
        let unknown = start(t.app.handle(), &t.engine(), "nope", false);
        let expected = WhisperState::Denied {
            target_id: "nope".into(),
            reason: WhisperDeniedReason::UnknownTarget,
            channel: None,
        };
        assert_eq!(unknown, expected);
        assert_eq!(next(&rx), expected, "the UI hears the refusal");

        let people = WhisperTarget {
            receivers: WhisperReceivers::People {
                names: vec!["Anna".into()],
            },
            ..target("team", Some("F9"))
        };
        t.block_on(save_targets(&t.engine(), &[people]))
            .expect("save");
        let state = start(t.app.handle(), &t.engine(), "team", true);
        assert_eq!(
            state,
            WhisperState::Denied {
                target_id: "team".into(),
                reason: WhisperDeniedReason::NoVoiceServer,
                channel: None,
            }
        );
        assert_eq!(next(&rx), state);

        // Nothing is being held, so stopping and the engine's end announce nothing.
        stop(t.app.handle(), &t.engine(), None);
        on_engine_ended(t.app.handle()).expect("nothing to end");
        assert!(rx.try_recv().is_err());

        // A held key ends only its own whisper; ending one tells the UI it is over.
        *active() = Some("team".into());
        stop(t.app.handle(), &t.engine(), Some("raid"));
        assert!(rx.try_recv().is_err(), "another key's release ends nothing");
        stop(t.app.handle(), &t.engine(), Some("team"));
        assert_eq!(next(&rx), WhisperState::Idle);
        assert_eq!(*active(), None);
        *active() = Some("team".into());
        on_engine_ended(t.app.handle()).expect("ended");
        assert_eq!(next(&rx), WhisperState::Idle);
        assert_eq!(*active(), None);
    }

    #[test]
    fn saved_targets_come_back_with_their_keys() {
        let t = crate::test_support::TestApp::new();
        let people = WhisperTarget {
            receivers: WhisperReceivers::People {
                names: vec![" Anna ".into()],
            },
            ..target("team", Some("F9"))
        };
        let stored = t
            .block_on(save_targets(&t.engine(), &[people, target("raid", None)]))
            .expect("save");
        assert_eq!(stored.whisper_targets.len(), 2);
        assert_eq!(
            target_keys(&stored),
            [("team".to_owned(), "F9".to_owned())],
            "only targets with a key get one registered"
        );
        let setup = whisper_setup(t.engine()).expect("setup");
        let ids: Vec<&str> = setup.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["team", "raid"]);
        assert_eq!(
            setup.targets[0].receivers,
            WhisperReceivers::People {
                names: vec!["Anna".into()]
            }
        );

        assert_eq!(
            whisper_key_check(t.engine(), "team".into(), "F9".into()).expect("own key"),
            "F9"
        );
        assert_eq!(
            whisper_key_check(t.engine(), "raid".into(), "F9".into())
                .expect_err("taken by team")
                .code,
            ErrorCode::InvalidInput
        );
        assert!(
            t.block_on(save_targets(
                &t.engine(),
                &[target("a", None), target("a", None)]
            ))
            .is_err()
        );
        assert_eq!(
            whisper_setup(t.engine()).expect("setup").targets.len(),
            2,
            "a refused list changes nothing"
        );
    }

    /// On the connected server, once it carries voice, a saved shout target starts a whisper,
    /// which the UI hears as active, and stopping it tells the UI it is over.
    fn shout_on_a_connected_server(
        t: &mut crate::test_support::TestApp,
        rx: &std::sync::mpsc::Receiver<WhisperState>,
        port: u16,
        username: &str,
        confirm_join: impl FnOnce(u32),
    ) {
        let _turn = WHISPERING.lock().unwrap_or_else(PoisonError::into_inner);
        let server = t.connect(port, username);
        // Joining a channel makes the server the voice server, which whispers go to.
        let raid = t
            .engine()
            .snapshot_of(server)
            .and_then(|s| s.channels.into_iter().find(|c| c.name == "Raid"))
            .expect("the Raid channel")
            .id;
        t.engine().join_channel(server, raid).expect("join");
        confirm_join(raid);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        // The server confirms the move and the unmute that comes with voice a moment later; until
        // then the user may still be muted from before, and a muted user cannot whisper.
        let can_talk = || {
            t.engine().voice_server() == Some(server)
                && t.engine().snapshot_of(server).is_some_and(|s| {
                    s.users.iter().any(|u| {
                        u.session == s.self_session
                            && u.channel_id == raid
                            && !u.self_mute
                            && !u.self_deaf
                    })
                })
        };
        while !can_talk() {
            assert!(
                std::time::Instant::now() < deadline,
                "no unmuted voice server"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        t.block_on(save_targets(&t.engine(), &[target("raid", None)]))
            .expect("save");
        // The snapshot shows the own mute as just requested, but whispering goes by the server's
        // echo of the unmute, which can come a moment later. The engine's own start reads that
        // echo and tells the UI nothing, so it probes until the server has confirmed.
        let receivers = t
            .engine()
            .settings()
            .expect("settings")
            .whisper_targets
            .into_iter()
            .find(|saved| saved.id == "raid")
            .expect("the saved target")
            .receivers;
        let started = std::iter::repeat_with(|| t.engine().whisper_start(&receivers))
            .inspect(|_| std::thread::sleep(std::time::Duration::from_millis(20)))
            .take_while(|_| std::time::Instant::now() < deadline)
            .find(|result| *result != Err(WhisperDenied::Muted));
        assert_eq!(
            started,
            Some(Ok(())),
            "the server never confirmed the unmute"
        );
        t.engine().whisper_stop();
        let active = WhisperState::Active {
            target_id: "raid".into(),
            held: false,
        };
        assert_eq!(start(t.app.handle(), &t.engine(), "raid", false), active);
        assert_eq!(next(rx), active);
        assert_eq!(active_target().as_deref(), Some("raid"));
        stop(t.app.handle(), &t.engine(), None);
        assert_eq!(next(rx), WhisperState::Idle);
        assert_eq!(active_target(), None);
    }

    fn active_target() -> Option<String> {
        active().clone()
    }

    #[test]
    fn a_shout_target_whispers_on_the_fake_server() {
        use mumble_client_protocol::framing::MessageType;
        use mumble_client_protocol::proto;
        use mumcord_engine::test_server::{FakeServer, Welcome};
        let server = FakeServer::start(Welcome::default().channel(7, 0, "Raid"));
        let (mut t, rx) = app_with_events();
        // The fake server does not answer the move; it confirms it the way a real server does.
        shout_on_a_connected_server(&mut t, &rx, server.port, "Shouter", |raid| {
            server.send(
                MessageType::UserState,
                &proto::UserState {
                    session: Some(mumcord_engine::test_server::OWN_SESSION),
                    channel_id: Some(raid),
                    self_mute: Some(false),
                    self_deaf: Some(false),
                    ..Default::default()
                },
            );
        });
        let target: proto::VoiceTarget = server.expect(MessageType::VoiceTarget);
        assert_eq!(target.targets.len(), 1);
        assert_eq!(target.targets[0].channel_id, Some(7));
        assert_eq!(target.targets[0].children, Some(true));
    }

    #[test]
    fn a_shout_target_whispers_on_the_local_test_server() {
        let Some(port) = crate::test_support::live_port() else {
            return;
        };
        let (mut t, rx) = app_with_events();
        let name = crate::test_support::unique_name("shouter");
        shout_on_a_connected_server(&mut t, &rx, port, &name, |_| {});
    }
}
