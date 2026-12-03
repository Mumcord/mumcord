//! What running Mumble plugins learn about the connected servers (spec 19, phase A): the
//! events of FR-19.31 and the answers to the read-only API functions of FR-19.32.
//!
//! [`Sessions`] is a small registry of the synchronised server connections. A server enters it
//! when its sync is complete and leaves it when its connection ends; every entry gets a
//! connection id of its own, counted up from 1 and never reused in a run (FR-19.34). The
//! session task reports what the server changes (people and channels, `session/dispatch.rs`),
//! and the engine's event output reports what comes from elsewhere (talking from the voice
//! task, the connection state, local mutes), exactly what the UI is told. Nothing here is
//! called from an audio thread.
//!
//! # How questions are answered
//!
//! A plugin's question arrives on a thread of its supervisor and the plugin waits at most a
//! second. The engine's `core` lock is held while audio devices start, which can take longer,
//! and the session tasks are async, so [`SessionApi`] takes neither path. It reads:
//! - the registry, behind a lock of its own that is only ever held for a lookup or for
//!   queueing events (queueing never waits, see `PluginProcess::send_event`);
//! - the server state the protocol client keeps (`Handle::with_state`), which is the state the
//!   whole engine reads and is locked only while one message is applied or one value is read.
//!   A second copy of users and channels would only add a way to be out of date;
//! - atomics for the local user's microphone mode, mute and deafen.
//!
//! The few things the protocol state does not hold are kept per connection in the registry:
//! the server certificate's hash, who is muted locally, who is talking, the channel names
//! (to tell a new channel from a renamed one) and which large texts were already requested.
//!
//! # Order of events
//!
//! Lock order: `core` → registry → the manager's state. Events are queued for the plugins
//! while the registry is locked, so every plugin sees them in the order the registry changed.
//!
//! The order follows what upstream's `MumblePlugin.h` documents. A server whose sync is
//! complete is announced as upstream's client builds it up while it connects:
//! `mumble_onServerConnected`, then `mumble_onChannelAdded` and `mumble_onChannelRenamed` for
//! every channel but the root (giving a new channel its name counts as renaming), then
//! `mumble_onUserAdded` and `mumble_onChannelEntered` (no previous channel) for every person
//! already there, the local user included, and last `mumble_onServerSynchronized`. Upstream
//! puts each person into the root channel first and moves them from there; that detour is an
//! effect of how its user model is built, not something the header documents, and is left out.
//!
//! After that: a person who joins is `mumble_onUserAdded` then `mumble_onChannelEntered` (no
//! previous channel), a move is `mumble_onChannelExited` then `mumble_onChannelEntered`, a
//! person who leaves is `mumble_onChannelExited` then `mumble_onUserRemoved`, a new channel is
//! `mumble_onChannelAdded` then `mumble_onChannelRenamed`.
//!
//! A plugin that starts while servers are connected is told only `mumble_onServerConnected`
//! and `mumble_onServerSynchronized` for each of them, without missing or doubling a
//! connection that comes or goes at that moment. Upstream tells a plugin loaded while
//! connected nothing at all, so its plugins ask for the people and channels themselves in
//! that case; the two events only save them from having to ask whether a server is there.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use mumble_client_protocol::{Channel, Handle, ServerState, User, UserChange, WhisperKind};
use mumcord_audio::dsp::{DspControls, TalkMode};
use mumcord_mumble_plugins::protocol::{TalkingState, TransmissionMode};
use mumcord_store::ServerId;

use super::{ApiError, ApiRequest, ApiResponse, Inner, MumbleApiSource, PluginEvent};
use crate::session::{ConnState, EngineEvent, lock};
use crate::voice::VoiceShared;

#[cfg(test)]
mod tests;

/// The root channel, which every server has and which is therefore never announced as added.
const ROOT_CHANNEL: u32 = 0;

/// Hands plugin data (server, sender, data id, payload) to the running plugins.
type DataListener = Box<dyn Fn(ServerId, u32, String, Vec<u8>) + Send + Sync>;

/// The engine's access to one synchronised server.
pub(crate) trait ServerLink: Send + Sync + 'static {
    /// Reads the server state; `read` must be quick, the connection waits for it.
    fn read(&self, read: &mut dyn FnMut(&ServerState));
    /// Asks the server for comments (by session) and channel descriptions (by channel id) it
    /// announced only by hash. `false` if the connection is gone.
    fn request_blobs(&self, comments: &[u32], descriptions: &[u32]) -> bool;
    /// Sends a Mumble plugin's data to `users` behind Mumcord's own plugin data (FR-19.46).
    /// `false` if the server cannot take it.
    fn send_plugin_data(&self, users: &[u32], data_id: &str, data: Vec<u8>) -> bool;
}

impl ServerLink for Handle {
    fn read(&self, read: &mut dyn FnMut(&ServerState)) {
        self.with_state(|state| read(state));
    }

    fn request_blobs(&self, comments: &[u32], descriptions: &[u32]) -> bool {
        Handle::request_blobs(self, &[], comments, descriptions).is_ok()
    }

    fn send_plugin_data(&self, users: &[u32], data_id: &str, data: Vec<u8>) -> bool {
        // The low lane goes only while none of Mumcord's own plugin data waits.
        self.send_plugin_data_low(users, data_id, data).is_ok()
    }
}

/// A large text the server announced only by its hash.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Blob {
    Comment { session: u32, hash: Vec<u8> },
    Description { channel: u32, hash: Vec<u8> },
}

/// What a person's voice is doing, as far as the UI is told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Voice {
    talking: bool,
    /// Set while their voice reaches us as a whisper or a shout.
    whisper: Option<WhisperKind>,
}

impl Voice {
    /// Upstream's talking state (FR-19.35). "Talking while muted" never arises: Mumcord does
    /// not report a muted microphone as talking.
    fn state(self) -> TalkingState {
        match (self.talking, self.whisper) {
            (false, _) => TalkingState::Passive,
            (true, None) => TalkingState::Talking,
            (true, Some(WhisperKind::Whisper)) => TalkingState::Whispering,
            (true, Some(WhisperKind::Shout)) => TalkingState::Shouting,
        }
    }
}

struct Connection {
    server_id: ServerId,
    link: Arc<dyn ServerLink>,
    /// Hex SHA-1 of the server's certificate, which is what upstream calls the server hash.
    server_hash: Option<String>,
    /// Names by channel id, to tell a new channel from a renamed one.
    channel_names: HashMap<u32, String>,
    voices: HashMap<u32, Voice>,
    locally_muted: HashSet<u32>,
    /// Texts already asked for, so a plugin that keeps asking does not make Mumcord flood the
    /// server. The protocol state keeps a text until its hash changes.
    requested: HashSet<Blob>,
}

#[derive(Default)]
struct State {
    last_connection: i32,
    connections: BTreeMap<i32, Connection>,
    /// The server selected in the window, as far as the app has said.
    selected: Option<ServerId>,
}

impl State {
    fn of_server(&mut self, server_id: ServerId) -> Option<(i32, &mut Connection)> {
        self.connections
            .iter_mut()
            .find(|(_, connection)| connection.server_id == server_id)
            .map(|(id, connection)| (*id, connection))
    }

    /// The connection `getActiveServerConnection` names (FR-19.34, Q3): the server selected
    /// in the window, else the one connected for the longest time.
    fn active(&self) -> Option<i32> {
        self.connections
            .iter()
            .find(|(_, connection)| Some(connection.server_id) == self.selected)
            .or_else(|| self.connections.iter().next())
            .map(|(id, _)| *id)
    }
}

/// The synchronised server connections as Mumble plugins see them. See the module docs.
pub(crate) struct Sessions {
    /// Hands an event to the running plugins.
    listener: OnceLock<Box<dyn Fn(PluginEvent) + Send + Sync>>,
    /// Hands plugin data of other users to the running plugins.
    data: OnceLock<DataListener>,
    state: Mutex<State>,
    /// Counts the settings changes Mumble plugins made, so the app can show them (FR-19.48).
    settings_changes: tokio::sync::watch::Sender<u64>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self {
            listener: OnceLock::new(),
            data: OnceLock::new(),
            state: Mutex::new(State::default()),
            settings_changes: tokio::sync::watch::Sender::new(0),
        }
    }
}

impl Sessions {
    /// From now on the plugins of `manager` are told what happens on the servers.
    pub(super) fn attach(&self, manager: &Arc<Inner>) {
        // Weak: the manager owns the answers ([`SessionApi`]), which hold this registry.
        let manager = Arc::downgrade(manager);
        let receiver = manager.clone();
        self.listen(Box::new(move |event| {
            if let Some(manager) = manager.upgrade() {
                manager.broadcast(event);
            }
        }));
        let delivered = self
            .data
            .set(Box::new(move |server_id, sender, data_id, data| {
                if let Some(manager) = receiver.upgrade() {
                    manager.deliver_data(server_id, sender, data_id, data);
                }
            }));
        if delivered.is_err() {
            tracing::error!("the Mumble plugins already receive plugin data");
        }
    }

    /// Plugin data another user sent (FR-19.45). The session task calls this only for data of
    /// people who are not blocked; Mumcord's own ids never go further.
    pub(crate) fn plugin_data(
        &self,
        server_id: ServerId,
        sender: Option<u32>,
        data_id: &str,
        data: &[u8],
    ) {
        let (Some(sender), Some(deliver)) = (sender, self.data.get()) else {
            return;
        };
        if super::gate::is_mumcord_id(data_id) {
            return;
        }
        deliver(server_id, sender, data_id.to_owned(), data.to_vec());
    }

    fn listen(&self, listener: Box<dyn Fn(PluginEvent) + Send + Sync>) {
        // Set once per engine; a second manager is never created (`open_mumble_plugins`).
        if self.listener.set(listener).is_err() {
            tracing::error!("the Mumble plugins already follow the servers");
        }
    }

    /// Changes the registry and tells the running plugins the events `change` collects, in
    /// that order, before anything else can change the registry.
    fn change(&self, change: impl FnOnce(&mut State, &mut Vec<PluginEvent>)) {
        let mut state = lock(&self.state);
        let mut events = Vec::new();
        change(&mut state, &mut events);
        if events.is_empty() {
            return;
        }
        if let Some(listener) = self.listener.get() {
            events.into_iter().for_each(listener);
        }
    }

    /// The app says which server its window shows (`None`: none).
    pub(crate) fn select(&self, server_id: Option<ServerId>) {
        lock(&self.state).selected = server_id;
    }

    /// A server finished its sync. `locally_muted` are the sessions the user has muted.
    pub(crate) fn connected(
        &self,
        server_id: ServerId,
        link: Arc<dyn ServerLink>,
        server_hash: Option<String>,
        locally_muted: HashSet<u32>,
    ) {
        // Read before the registry is locked: the two locks are never held together.
        let mut channel_names = HashMap::new();
        let mut people = Vec::new();
        link.read(&mut |state| {
            channel_names = state
                .channels
                .values()
                .map(|channel| (channel.id, channel.name.clone()))
                .collect();
            people = state
                .users
                .values()
                .map(|user| (user.session, user.channel_id))
                .collect();
        });
        // By id, so that every plugin and every run sees the same order.
        let mut channels: Vec<i32> = channel_names
            .keys()
            .filter(|id| **id != ROOT_CHANNEL)
            .filter_map(|id| channel_id(*id))
            .collect();
        channels.sort_unstable();
        people.sort_unstable();
        self.change(|state, events| {
            end(state, server_id, events);
            state.last_connection = state.last_connection.saturating_add(1);
            let connection = state.last_connection;
            state.connections.insert(
                connection,
                Connection {
                    server_id,
                    link,
                    server_hash,
                    channel_names,
                    voices: HashMap::new(),
                    locally_muted,
                    requested: HashSet::new(),
                },
            );
            tracing::debug!(connection, "server connection offered to Mumble plugins");
            events.push(PluginEvent::ServerConnected { connection });
            for channel in channels {
                events.extend(channel_added(connection, channel));
            }
            for (user, channel) in people {
                events.extend(user_added(connection, user, channel));
            }
            events.push(PluginEvent::ServerSynchronized { connection });
        });
    }

    /// Engine events that concern Mumble plugins but do not come from the server's messages.
    pub(crate) fn observe(&self, server: Option<ServerId>, event: &EngineEvent) {
        let Some(server_id) = server else {
            return;
        };
        match event {
            EngineEvent::StateChanged(state) if !matches!(state, ConnState::Connected { .. }) => {
                self.change(|state, events| end(state, server_id, events));
            }
            EngineEvent::TalkStateChanged { session, talking } => {
                self.voice(server_id, *session, |voice| voice.talking = *talking);
            }
            EngineEvent::IncomingWhisperChanged { session, kind } => {
                self.voice(server_id, *session, |voice| voice.whisper = *kind);
            }
            EngineEvent::UserUpserted(user) => {
                if let Some((_, connection)) = lock(&self.state).of_server(server_id) {
                    if user.local_mute {
                        connection.locally_muted.insert(user.session);
                    } else {
                        connection.locally_muted.remove(&user.session);
                    }
                }
            }
            _ => {}
        }
    }

    fn voice(&self, server_id: ServerId, session: u32, set: impl FnOnce(&mut Voice)) {
        self.change(|state, events| {
            let Some((connection, entry)) = state.of_server(server_id) else {
                return;
            };
            let voice = entry.voices.entry(session).or_default();
            let before = voice.state();
            set(voice);
            let after = voice.state();
            if *voice == Voice::default() {
                entry.voices.remove(&session);
            }
            if before != after {
                events.push(PluginEvent::UserTalkingStateChanged {
                    connection,
                    user: session,
                    state: after,
                });
            }
        });
    }

    /// The server reported a person: new, moved or otherwise changed.
    pub(crate) fn user_updated(&self, server_id: ServerId, change: &UserChange) {
        let previous = match (change.joined, change.moved_from) {
            (true, _) => None,
            (false, Some(previous)) if previous != change.user.channel_id => Some(previous),
            _ => return,
        };
        let user = change.user.session;
        let Some(new_channel) = channel_id(change.user.channel_id) else {
            return;
        };
        self.change(|state, events| {
            let Some((connection, _)) = state.of_server(server_id) else {
                return;
            };
            match previous.map(channel_id) {
                None => events.extend(user_added(connection, user, change.user.channel_id)),
                Some(previous) => {
                    if let Some(channel) = previous {
                        events.push(PluginEvent::ChannelExited {
                            connection,
                            user,
                            channel,
                        });
                    }
                    events.push(PluginEvent::ChannelEntered {
                        connection,
                        user,
                        previous_channel: previous,
                        new_channel,
                    });
                }
            }
        });
    }

    /// A person left the server.
    pub(crate) fn user_removed(&self, server_id: ServerId, user: &User) {
        self.change(|state, events| {
            let Some((connection, entry)) = state.of_server(server_id) else {
                return;
            };
            entry.voices.remove(&user.session);
            entry.locally_muted.remove(&user.session);
            if let Some(channel) = channel_id(user.channel_id) {
                events.push(PluginEvent::ChannelExited {
                    connection,
                    user: user.session,
                    channel,
                });
            }
            events.push(PluginEvent::UserRemoved {
                connection,
                user: user.session,
            });
        });
    }

    /// The server reported a channel: new, renamed or otherwise changed.
    pub(crate) fn channel_updated(&self, server_id: ServerId, channel: &Channel) {
        self.change(|state, events| {
            let Some((connection, entry)) = state.of_server(server_id) else {
                return;
            };
            let known = entry.channel_names.get(&channel.id);
            if known == Some(&channel.name) {
                return;
            }
            let added = known.is_none();
            entry.channel_names.insert(channel.id, channel.name.clone());
            let Some(channel) = channel_id(channel.id) else {
                return;
            };
            if added {
                events.extend(channel_added(connection, channel));
            } else {
                events.push(PluginEvent::ChannelRenamed {
                    connection,
                    channel,
                });
            }
        });
    }

    pub(crate) fn channel_removed(&self, server_id: ServerId, channel: u32) {
        self.change(|state, events| {
            let Some((connection, entry)) = state.of_server(server_id) else {
                return;
            };
            if entry.channel_names.remove(&channel).is_some()
                && let Some(channel) = channel_id(channel)
            {
                events.push(PluginEvent::ChannelRemoved {
                    connection,
                    channel,
                });
            }
        });
    }

    fn active(&self) -> Option<i32> {
        lock(&self.state).active()
    }

    /// What answering a question about `connection` needs from the registry.
    fn lookup(&self, connection: i32, user: Option<u32>) -> Option<(Arc<dyn ServerLink>, Extras)> {
        let state = lock(&self.state);
        let entry = state.connections.get(&connection)?;
        let extras = Extras {
            server_hash: entry.server_hash.clone(),
            locally_muted: user.is_some_and(|user| entry.locally_muted.contains(&user)),
        };
        Some((entry.link.clone(), extras))
    }

    /// Asks the server for a text a plugin wanted and Mumcord holds only the hash of
    /// (FR-19.36); once per text.
    fn request(&self, connection: i32, blob: Blob) {
        let link = {
            let mut state = lock(&self.state);
            let Some(entry) = state.connections.get_mut(&connection) else {
                return;
            };
            if !entry.requested.insert(blob.clone()) {
                return;
            }
            entry.link.clone()
        };
        let sent = match blob {
            Blob::Comment { session, .. } => link.request_blobs(&[session], &[]),
            Blob::Description { channel, .. } => link.request_blobs(&[], &[channel]),
        };
        if !sent {
            tracing::warn!(
                connection,
                "a text asked for by a Mumble plugin could not be requested"
            );
        }
    }

    /// The server of a connection id.
    pub(crate) fn server_of(&self, connection: i32) -> Option<ServerId> {
        lock(&self.state)
            .connections
            .get(&connection)
            .map(|entry| entry.server_id)
    }

    /// The connection id of a server, if it is offered to plugins.
    pub(crate) fn connection_of_server(&self, server_id: ServerId) -> Option<i32> {
        lock(&self.state).of_server(server_id).map(|(id, _)| id)
    }

    /// The local user's session on a connection.
    pub(crate) fn local_user(&self, connection: i32) -> Option<u32> {
        let link = lock(&self.state).connections.get(&connection)?.link.clone();
        let mut own = None;
        link.read(&mut |state| own = state.session);
        own
    }

    /// Sends a plugin's data (already checked by the manager) to people on a connection. Every
    /// receiver must be there; the server would drop the others silently.
    pub(crate) fn send_data(
        &self,
        connection: i32,
        users: &[u32],
        data_id: &str,
        data: Vec<u8>,
    ) -> Result<(), ApiError> {
        let link = lock(&self.state)
            .connections
            .get(&connection)
            .map(|entry| entry.link.clone())
            .ok_or(ApiError::ConnectionNotFound)?;
        let mut known = false;
        link.read(&mut |state| known = users.iter().all(|u| state.users.contains_key(u)));
        if !known {
            return Err(ApiError::UserNotFound);
        }
        if link.send_plugin_data(users, data_id, data) {
            Ok(())
        } else {
            Err(ApiError::OperationUnsupportedByServer)
        }
    }

    /// A Mumble plugin changed Mumcord's settings.
    pub(crate) fn settings_changed(&self) {
        self.settings_changes.send_modify(|count| *count += 1);
    }

    /// Changes with every settings change a Mumble plugin made.
    pub(crate) fn settings_changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.settings_changes.subscribe()
    }

    fn connections(&self, greet: &mut dyn FnMut(&[i32])) {
        let state = lock(&self.state);
        let connections: Vec<i32> = state.connections.keys().copied().collect();
        // Still locked: no server comes or goes until the plugin is told about these.
        greet(&connections);
    }
}

/// Ends the connection of `server_id`, if it has one.
fn end(state: &mut State, server_id: ServerId, events: &mut Vec<PluginEvent>) {
    if let Some((connection, _)) = state.of_server(server_id) {
        state.connections.remove(&connection);
        tracing::debug!(connection, "server connection of Mumble plugins ended");
        events.push(PluginEvent::ServerDisconnected { connection });
    }
}

/// A channel the plugins have not heard of. Upstream's header counts giving a new channel its
/// name as renaming it, so both events are due.
fn channel_added(connection: i32, channel: i32) -> [PluginEvent; 2] {
    [
        PluginEvent::ChannelAdded {
            connection,
            channel,
        },
        PluginEvent::ChannelRenamed {
            connection,
            channel,
        },
    ]
}

/// A person the plugins have not heard of, in `channel`: one who joins, or one who is there
/// when the local user connects. A channel beyond the plugin interface's ids is not entered.
fn user_added(connection: i32, user: u32, channel: u32) -> impl Iterator<Item = PluginEvent> {
    let entered = channel_id(channel).map(|new_channel| PluginEvent::ChannelEntered {
        connection,
        user,
        previous_channel: None,
        new_channel,
    });
    std::iter::once(PluginEvent::UserAdded { connection, user }).chain(entered)
}

/// The plugin interface counts channels in `int`; a server id beyond that has no plugin id.
fn channel_id(id: u32) -> Option<i32> {
    i32::try_from(id).ok()
}

/// The local user's microphone, which Mumcord has once for all servers.
#[derive(Debug, Clone, Copy)]
struct Local {
    mode: TransmissionMode,
    muted: bool,
    deafened: bool,
}

/// What the registry adds to the server state for one question.
#[derive(Debug, Clone, Default)]
struct Extras {
    server_hash: Option<String>,
    /// Whether the user the question names is muted locally.
    locally_muted: bool,
}

/// The connection a question is about; `None` for the questions about the local user.
fn connection_of(request: &ApiRequest) -> Option<i32> {
    use ApiRequest as R;
    match request {
        R::GetActiveServerConnection
        | R::GetLocalUserTransmissionMode
        | R::IsLocalUserMuted
        | R::IsLocalUserDeafened => None,
        R::IsConnectionSynchronized { connection }
        | R::GetLocalUserId { connection }
        | R::GetUserName { connection, .. }
        | R::GetChannelName { connection, .. }
        | R::GetAllUsers { connection }
        | R::GetAllChannels { connection }
        | R::GetChannelOfUser { connection, .. }
        | R::GetUsersInChannel { connection, .. }
        | R::IsUserLocallyMuted { connection, .. }
        | R::GetUserHash { connection, .. }
        | R::GetServerHash { connection }
        | R::GetUserComment { connection, .. }
        | R::GetChannelDescription { connection, .. }
        | R::FindUserByName { connection, .. }
        | R::FindChannelByName { connection, .. } => Some(*connection),
        // Not answered from session state; see `is_phase_b`.
        R::RequestLocalUserTransmissionMode { .. }
        | R::RequestUserMove { .. }
        | R::RequestMicrophoneActivationOverwrite { .. }
        | R::RequestLocalMute { .. }
        | R::RequestLocalUserMute { .. }
        | R::RequestLocalUserDeaf { .. }
        | R::RequestSetLocalUserComment { .. }
        | R::GetMumbleSetting { .. }
        | R::SetMumbleSetting { .. }
        | R::SendData { .. }
        | R::PlaySample { .. } => None,
    }
}

/// The calls of spec 19 phase B, which `SessionApi` does not carry out (yet).
fn is_phase_b(request: &ApiRequest) -> bool {
    use ApiRequest as R;
    matches!(
        request,
        R::RequestLocalUserTransmissionMode { .. }
            | R::RequestUserMove { .. }
            | R::RequestMicrophoneActivationOverwrite { .. }
            | R::RequestLocalMute { .. }
            | R::RequestLocalUserMute { .. }
            | R::RequestLocalUserDeaf { .. }
            | R::RequestSetLocalUserComment { .. }
            | R::GetMumbleSetting { .. }
            | R::SetMumbleSetting { .. }
            | R::SendData { .. }
            | R::PlaySample { .. }
    )
}

fn user_of(request: &ApiRequest) -> Option<u32> {
    match request {
        ApiRequest::IsUserLocallyMuted { user, .. } => Some(*user),
        _ => None,
    }
}

/// Answers a question about one server from its state. The second value is a text to ask
/// the server for.
fn answer_from(
    state: &ServerState,
    extras: &Extras,
    request: &ApiRequest,
) -> (ApiResponse, Option<Blob>) {
    use ApiRequest as R;
    use ApiResponse as A;
    let error = |error| (A::Error(error), None);
    let Some(own) = state.session else {
        // Only a synchronised server is offered to plugins; this is the moment a connection
        // is being replaced.
        return match request {
            R::IsConnectionSynchronized { .. } => (A::Bool(false), None),
            _ => error(ApiError::ConnectionUnsynchronized),
        };
    };
    let user = |session: &u32| state.users.get(session).ok_or(ApiError::UserNotFound);
    let channel = |id: &i32| {
        u32::try_from(*id)
            .ok()
            .and_then(|id| state.channels.get(&id))
            .ok_or(ApiError::ChannelNotFound)
    };
    let plain = |response: Result<ApiResponse, ApiError>| (response.unwrap_or_else(A::Error), None);
    match request {
        R::IsConnectionSynchronized { .. } => (A::Bool(true), None),
        R::GetLocalUserId { .. } => (A::User(own), None),
        R::GetUserName { user: id, .. } => plain(user(id).map(|u| A::Text(u.name.clone()))),
        R::GetChannelName { channel: id, .. } => {
            plain(channel(id).map(|c| A::Text(c.name.clone())))
        }
        R::GetAllUsers { .. } => (A::Users(state.users.keys().copied().collect()), None),
        R::GetAllChannels { .. } => (
            A::Channels(
                state
                    .channels
                    .keys()
                    .copied()
                    .filter_map(channel_id)
                    .collect(),
            ),
            None,
        ),
        R::GetChannelOfUser { user: id, .. } => plain(user(id).and_then(|u| {
            channel_id(u.channel_id)
                .map(A::Channel)
                .ok_or(ApiError::ChannelNotFound)
        })),
        R::GetUsersInChannel { channel: id, .. } => {
            plain(channel(id).map(|c| A::Users(state.users_in(c.id).map(|u| u.session).collect())))
        }
        R::IsUserLocallyMuted { user: id, .. } => {
            plain(user(id).map(|_| A::Bool(extras.locally_muted)))
        }
        // A person without a certificate has an empty hash, as in upstream.
        R::GetUserHash { user: id, .. } => {
            plain(user(id).map(|u| A::Text(u.cert_hash.clone().unwrap_or_default())))
        }
        R::GetServerHash { .. } => plain(
            extras
                .server_hash
                .clone()
                .map(A::Text)
                .ok_or(ApiError::Generic),
        ),
        R::GetUserComment { user: id, .. } => match user(id) {
            Err(e) => error(e),
            Ok(u) => text(&u.comment, &u.comment_hash, |hash| Blob::Comment {
                session: u.session,
                hash,
            }),
        },
        R::GetChannelDescription { channel: id, .. } => match channel(id) {
            Err(e) => error(e),
            Ok(c) => text(&c.description, &c.description_hash, |hash| {
                Blob::Description {
                    channel: c.id,
                    hash,
                }
            }),
        },
        R::FindUserByName { name, .. } => plain(
            state
                .users
                .values()
                .find(|u| u.name == *name)
                .map(|u| A::User(u.session))
                .ok_or(ApiError::UserNotFound),
        ),
        R::FindChannelByName { name, .. } => plain(
            state
                .channels
                .values()
                .filter(|c| c.name == *name)
                .find_map(|c| channel_id(c.id))
                .map(A::Channel)
                .ok_or(ApiError::ChannelNotFound),
        ),
        R::GetActiveServerConnection
        | R::GetLocalUserTransmissionMode
        | R::IsLocalUserMuted
        | R::IsLocalUserDeafened => error(ApiError::Internal),
        R::RequestLocalUserTransmissionMode { .. }
        | R::RequestUserMove { .. }
        | R::RequestMicrophoneActivationOverwrite { .. }
        | R::RequestLocalMute { .. }
        | R::RequestLocalUserMute { .. }
        | R::RequestLocalUserDeaf { .. }
        | R::RequestSetLocalUserComment { .. }
        | R::GetMumbleSetting { .. }
        | R::SetMumbleSetting { .. }
        | R::SendData { .. }
        | R::PlaySample { .. } => error(ApiError::Generic),
    }
}

/// A comment or description as received from the server (FR-19.36): the text, an empty text
/// if there is none, or "not here yet" if only its hash is known.
fn text(
    text: &Option<String>,
    hash: &Option<Vec<u8>>,
    blob: impl FnOnce(Vec<u8>) -> Blob,
) -> (ApiResponse, Option<Blob>) {
    match (text, hash) {
        (Some(text), _) => (ApiResponse::Text(text.clone()), None),
        (None, Some(hash)) => (
            ApiResponse::Error(ApiError::UnsynchronizedBlob),
            Some(blob(hash.clone())),
        ),
        (None, None) => (ApiResponse::Text(String::new()), None),
    }
}

fn answer(sessions: &Sessions, local: Local, request: &ApiRequest) -> ApiResponse {
    if is_phase_b(request) {
        return ApiResponse::Error(ApiError::Generic);
    }
    let Some(connection) = connection_of(request) else {
        return match request {
            ApiRequest::GetLocalUserTransmissionMode => ApiResponse::TransmissionMode(local.mode),
            ApiRequest::IsLocalUserMuted => ApiResponse::Bool(local.muted),
            ApiRequest::IsLocalUserDeafened => ApiResponse::Bool(local.deafened),
            _ => sessions.active().map_or(
                ApiResponse::Error(ApiError::NoActiveConnection),
                ApiResponse::Connection,
            ),
        };
    };
    let Some((link, extras)) = sessions.lookup(connection, user_of(request)) else {
        return ApiResponse::Error(ApiError::ConnectionNotFound);
    };
    let mut answered = None;
    link.read(&mut |state| answered = Some(answer_from(state, &extras, request)));
    let Some((response, blob)) = answered else {
        return ApiResponse::Error(ApiError::Internal);
    };
    if let Some(blob) = blob {
        sessions.request(connection, blob);
    }
    response
}

/// Answers the plugins' questions from the connected servers (FR-19.32 … FR-19.36).
pub(crate) struct SessionApi {
    pub(crate) sessions: Arc<Sessions>,
    pub(crate) controls: Arc<DspControls>,
    pub(crate) voice: Arc<VoiceShared>,
    pub(crate) actions: super::actions::Actions,
}

impl MumbleApiSource for SessionApi {
    fn answer(&self, _plugin_id: &str, request: ApiRequest) -> ApiResponse {
        use std::sync::atomic::Ordering;
        let local = Local {
            mode: match self.controls.mode() {
                TalkMode::Continuous => TransmissionMode::Continuous,
                TalkMode::VoiceActivation => TransmissionMode::VoiceActivation,
                TalkMode::PushToTalk => TransmissionMode::PushToTalk,
            },
            muted: self.voice.muted.load(Ordering::Relaxed),
            deafened: self.voice.deaf.load(Ordering::Relaxed),
        };
        answer(&self.sessions, local, &request)
    }

    fn with_connections(&self, greet: &mut dyn FnMut(&[i32])) {
        self.sessions.connections(greet);
    }

    fn act(&self, plugin_id: &str, request: ApiRequest) -> ApiResponse {
        self.actions.act(&self.sessions, plugin_id, request)
    }

    fn connection_of_server(&self, server_id: ServerId) -> Option<i32> {
        self.sessions.connection_of_server(server_id)
    }
}
