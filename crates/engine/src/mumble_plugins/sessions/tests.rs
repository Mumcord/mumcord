//! The registry and the answers on a server state built by hand.

use mumble_client_protocol::proto;

use super::*;

const SERVER: ServerId = 7;
const LOCAL: Local = Local {
    mode: TransmissionMode::PushToTalk,
    muted: true,
    deafened: false,
};

/// A server that exists only as its state.
/// Plugin data sent: receivers, id and payload.
type Sent = (Vec<u32>, String, Vec<u8>);
/// Plugin data handed on: server, sender, id and payload.
type Delivered = (ServerId, u32, String, Vec<u8>);

#[derive(Default)]
struct FakeServer {
    state: Mutex<ServerState>,
    /// Comments and descriptions asked for, in order.
    requested: Mutex<Vec<(Vec<u32>, Vec<u32>)>>,
    /// Plugin data sent: receivers, id and payload.
    sent: Mutex<Vec<Sent>>,
    /// The connection refuses every request, as one that just ended does.
    refusing: std::sync::atomic::AtomicBool,
}

impl ServerLink for FakeServer {
    fn read(&self, read: &mut dyn FnMut(&ServerState)) {
        read(&lock(&self.state));
    }

    fn request_blobs(&self, comments: &[u32], descriptions: &[u32]) -> bool {
        lock(&self.requested).push((comments.to_vec(), descriptions.to_vec()));
        !self.refusing.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn send_plugin_data(&self, users: &[u32], data_id: &str, data: Vec<u8>) -> bool {
        if self.refusing.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        lock(&self.sent).push((users.to_vec(), data_id.to_owned(), data));
        true
    }
}

impl FakeServer {
    fn channel(&self, id: u32, name: &str) -> Channel {
        lock(&self.state)
            .apply_channel_state(proto::ChannelState {
                channel_id: Some(id),
                parent: (id != 0).then_some(0),
                name: Some(name.into()),
                ..Default::default()
            })
            .expect("channel")
            .clone()
    }

    fn user(&self, message: proto::UserState) -> UserChange {
        lock(&self.state)
            .apply_user_state(message)
            .expect("user change")
    }

    fn join(&self, session: u32, name: &str, channel: u32) -> UserChange {
        self.user(proto::UserState {
            session: Some(session),
            name: Some(name.into()),
            channel_id: Some(channel),
            hash: Some(format!("hash-of-{name}")),
            ..Default::default()
        })
    }
}

/// Root, Lobby (1) and Raid (5); Alice (1, the local user) in Lobby, Bob (2) in Raid.
fn server() -> Arc<FakeServer> {
    let server = Arc::new(FakeServer::default());
    server.channel(0, "Root");
    server.channel(1, "Lobby");
    server.channel(5, "Raid");
    server.join(1, "Alice", 1);
    server.join(2, "Bob", 5);
    lock(&server.state).session = Some(1);
    server
}

struct Bench {
    sessions: Arc<Sessions>,
    server: Arc<FakeServer>,
    events: Arc<Mutex<Vec<PluginEvent>>>,
}

impl Bench {
    /// A registry whose events are collected, with `server()` connected as connection 1.
    fn new() -> Self {
        let bench = Self {
            sessions: Arc::default(),
            server: server(),
            events: Arc::default(),
        };
        let events = bench.events.clone();
        bench
            .sessions
            .listen(Box::new(move |event| lock(&events).push(event)));
        bench.connect(SERVER);
        bench
    }

    fn connect(&self, server_id: ServerId) {
        self.sessions.connected(
            server_id,
            self.server.clone(),
            Some("c0ffee".into()),
            HashSet::from([2]),
        );
    }

    fn take(&self) -> Vec<PluginEvent> {
        std::mem::take(&mut lock(&self.events))
    }

    fn ask(&self, request: ApiRequest) -> ApiResponse {
        answer(&self.sessions, LOCAL, &request)
    }

    fn observe(&self, event: EngineEvent) {
        self.sessions.observe(Some(SERVER), &event);
    }
}

/// What a plugin is told when `server()` finishes its sync as `connection`, in the order
/// upstream's header documents: channels but the root, then everyone there, then the sync.
fn announced(connection: i32) -> Vec<PluginEvent> {
    let channel = |channel| {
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
    };
    let person = |user, new_channel| {
        [
            PluginEvent::UserAdded { connection, user },
            PluginEvent::ChannelEntered {
                connection,
                user,
                previous_channel: None,
                new_channel,
            },
        ]
    };
    [PluginEvent::ServerConnected { connection }]
        .into_iter()
        .chain(channel(1))
        .chain(channel(5))
        .chain(person(1, 1))
        .chain(person(2, 5))
        .chain([PluginEvent::ServerSynchronized { connection }])
        .collect()
}

fn error(error: ApiError) -> ApiResponse {
    ApiResponse::Error(error)
}

#[test]
fn a_synchronised_server_is_announced_and_its_end_too() {
    let bench = Bench::new();
    assert_eq!(bench.take(), announced(1));
    // Still connected: nothing to tell.
    bench.observe(EngineEvent::StateChanged(ConnState::Connected {
        server_id: SERVER,
    }));
    assert_eq!(bench.take(), []);
    bench.observe(EngineEvent::StateChanged(ConnState::Reconnecting {
        server_id: SERVER,
        attempt: 1,
        max_attempts: 3,
        next_retry_secs: 1,
    }));
    assert_eq!(
        bench.take(),
        [PluginEvent::ServerDisconnected { connection: 1 }]
    );
    // Gone: a second report of the end tells nothing, and questions find no connection.
    bench.observe(EngineEvent::StateChanged(ConnState::Disconnected {
        error: None,
    }));
    assert_eq!(bench.take(), []);
    assert_eq!(
        bench.ask(ApiRequest::GetLocalUserId { connection: 1 }),
        error(ApiError::ConnectionNotFound)
    );
    assert_eq!(
        bench.ask(ApiRequest::GetActiveServerConnection),
        error(ApiError::NoActiveConnection)
    );
    // The reconnect is a new connection with a new id.
    bench.connect(SERVER);
    assert_eq!(bench.take(), announced(2));
}

#[test]
fn every_server_has_its_own_connection_and_the_selected_one_is_active() {
    let bench = Bench::new();
    bench.connect(8);
    assert_eq!(
        bench.ask(ApiRequest::GetActiveServerConnection),
        ApiResponse::Connection(1),
        "nothing selected: the server connected for the longest time"
    );
    bench.sessions.select(Some(8));
    assert_eq!(
        bench.ask(ApiRequest::GetActiveServerConnection),
        ApiResponse::Connection(2)
    );
    bench.sessions.select(Some(99));
    assert_eq!(
        bench.ask(ApiRequest::GetActiveServerConnection),
        ApiResponse::Connection(1),
        "the selected server is not connected"
    );
    bench.take();
    // Events carry the id of their own server.
    let carol = bench.server.join(3, "Carol", 1);
    bench.sessions.user_updated(8, &carol);
    assert_eq!(
        bench.take(),
        [
            PluginEvent::UserAdded {
                connection: 2,
                user: 3
            },
            PluginEvent::ChannelEntered {
                connection: 2,
                user: 3,
                previous_channel: None,
                new_channel: 1
            },
        ]
    );
    let mut told = Vec::new();
    bench
        .sessions
        .connections(&mut |connections| told = connections.to_vec());
    assert_eq!(told, [1, 2]);
}

#[test]
fn people_who_join_move_and_leave_are_reported_in_upstream_order() {
    let bench = Bench::new();
    bench.take();
    let joined = bench.server.join(3, "Carol", 1);
    bench.sessions.user_updated(SERVER, &joined);
    let moved = bench.server.user(proto::UserState {
        session: Some(3),
        channel_id: Some(5),
        ..Default::default()
    });
    bench.sessions.user_updated(SERVER, &moved);
    // A change that is neither a join nor a move tells nothing.
    let muted = bench.server.user(proto::UserState {
        session: Some(3),
        self_mute: Some(true),
        ..Default::default()
    });
    bench.sessions.user_updated(SERVER, &muted);
    let gone = lock(&bench.server.state)
        .apply_user_remove(3)
        .expect("removed");
    bench.sessions.user_removed(SERVER, &gone);
    assert_eq!(
        bench.take(),
        [
            PluginEvent::UserAdded {
                connection: 1,
                user: 3
            },
            PluginEvent::ChannelEntered {
                connection: 1,
                user: 3,
                previous_channel: None,
                new_channel: 1
            },
            PluginEvent::ChannelExited {
                connection: 1,
                user: 3,
                channel: 1
            },
            PluginEvent::ChannelEntered {
                connection: 1,
                user: 3,
                previous_channel: Some(1),
                new_channel: 5
            },
            PluginEvent::ChannelExited {
                connection: 1,
                user: 3,
                channel: 5
            },
            PluginEvent::UserRemoved {
                connection: 1,
                user: 3
            },
        ]
    );
}

#[test]
fn channels_are_added_renamed_and_removed() {
    let bench = Bench::new();
    bench.take();
    let added = bench.server.channel(9, "Tavern");
    bench.sessions.channel_updated(SERVER, &added);
    // The same name again (e.g. a new description) is no rename.
    bench.sessions.channel_updated(SERVER, &added);
    let renamed = bench.server.channel(9, "Inn");
    bench.sessions.channel_updated(SERVER, &renamed);
    bench.sessions.channel_removed(SERVER, 9);
    bench.sessions.channel_removed(SERVER, 9);
    // A channel that was there at the sync is known.
    let known = bench.server.channel(5, "Raid 2");
    bench.sessions.channel_updated(SERVER, &known);
    assert_eq!(
        bench.take(),
        [
            PluginEvent::ChannelAdded {
                connection: 1,
                channel: 9
            },
            // Its first name counts as a rename upstream.
            PluginEvent::ChannelRenamed {
                connection: 1,
                channel: 9
            },
            PluginEvent::ChannelRenamed {
                connection: 1,
                channel: 9
            },
            PluginEvent::ChannelRemoved {
                connection: 1,
                channel: 9
            },
            PluginEvent::ChannelRenamed {
                connection: 1,
                channel: 5
            },
        ]
    );
}

#[test]
fn talking_states_map_to_upstreams_values() {
    let bench = Bench::new();
    bench.take();
    let talk = |talking| EngineEvent::TalkStateChanged {
        session: 2,
        talking,
    };
    let whisper = |kind| EngineEvent::IncomingWhisperChanged { session: 2, kind };
    bench.observe(talk(true));
    bench.observe(talk(true));
    bench.observe(whisper(Some(WhisperKind::Whisper)));
    bench.observe(whisper(Some(WhisperKind::Shout)));
    bench.observe(talk(false));
    // The whisper mark ends after the voice: still passive.
    bench.observe(whisper(None));
    // A mark that comes before the voice shows with the first packet.
    bench.observe(whisper(Some(WhisperKind::Whisper)));
    bench.observe(talk(true));
    let states: Vec<TalkingState> = bench
        .take()
        .into_iter()
        .map(|event| match event {
            PluginEvent::UserTalkingStateChanged {
                connection: 1,
                user: 2,
                state,
            } => state,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(
        states,
        [
            TalkingState::Talking,
            TalkingState::Whispering,
            TalkingState::Shouting,
            TalkingState::Passive,
            TalkingState::Whispering,
        ]
    );
    // Talking on a server that is not connected tells nothing.
    bench.sessions.observe(Some(99), &talk(false));
    bench.sessions.observe(None, &talk(false));
    assert_eq!(bench.take(), []);
}

#[test]
fn questions_are_answered_from_the_server_state() {
    let bench = Bench::new();
    let c = 1;
    use ApiRequest as R;
    use ApiResponse as A;
    let text = |text: &str| A::Text(text.into());
    for (request, expected) in [
        (R::GetActiveServerConnection, A::Connection(1)),
        (R::IsConnectionSynchronized { connection: c }, A::Bool(true)),
        (R::GetLocalUserId { connection: c }, A::User(1)),
        (
            R::GetUserName {
                connection: c,
                user: 2,
            },
            text("Bob"),
        ),
        (
            R::GetChannelName {
                connection: c,
                channel: 5,
            },
            text("Raid"),
        ),
        (R::GetAllUsers { connection: c }, A::Users(vec![1, 2])),
        (
            R::GetAllChannels { connection: c },
            A::Channels(vec![0, 1, 5]),
        ),
        (
            R::GetChannelOfUser {
                connection: c,
                user: 2,
            },
            A::Channel(5),
        ),
        (
            R::GetUsersInChannel {
                connection: c,
                channel: 5,
            },
            A::Users(vec![2]),
        ),
        (
            R::GetUsersInChannel {
                connection: c,
                channel: 0,
            },
            A::Users(vec![]),
        ),
        (
            R::GetLocalUserTransmissionMode,
            A::TransmissionMode(TransmissionMode::PushToTalk),
        ),
        (
            R::IsUserLocallyMuted {
                connection: c,
                user: 2,
            },
            A::Bool(true),
        ),
        (
            R::IsUserLocallyMuted {
                connection: c,
                user: 1,
            },
            A::Bool(false),
        ),
        (R::IsLocalUserMuted, A::Bool(true)),
        (R::IsLocalUserDeafened, A::Bool(false)),
        (
            R::GetUserHash {
                connection: c,
                user: 2,
            },
            text("hash-of-Bob"),
        ),
        (R::GetServerHash { connection: c }, text("c0ffee")),
        (
            R::GetUserComment {
                connection: c,
                user: 2,
            },
            text(""),
        ),
        (
            R::GetChannelDescription {
                connection: c,
                channel: 5,
            },
            text(""),
        ),
        (
            R::FindUserByName {
                connection: c,
                name: "Bob".into(),
            },
            A::User(2),
        ),
        (
            R::FindChannelByName {
                connection: c,
                name: "Raid".into(),
            },
            A::Channel(5),
        ),
    ] {
        assert_eq!(bench.ask(request.clone()), expected, "{request:?}");
    }
}

#[test]
fn unknown_ids_get_upstreams_error_codes() {
    let bench = Bench::new();
    use ApiRequest as R;
    for (request, expected) in [
        (
            R::GetUserName {
                connection: 1,
                user: 9,
            },
            ApiError::UserNotFound,
        ),
        (
            R::GetChannelOfUser {
                connection: 1,
                user: 9,
            },
            ApiError::UserNotFound,
        ),
        (
            R::IsUserLocallyMuted {
                connection: 1,
                user: 9,
            },
            ApiError::UserNotFound,
        ),
        (
            R::GetUserHash {
                connection: 1,
                user: 9,
            },
            ApiError::UserNotFound,
        ),
        (
            R::GetUserComment {
                connection: 1,
                user: 9,
            },
            ApiError::UserNotFound,
        ),
        (
            R::FindUserByName {
                connection: 1,
                name: "bob".into(),
            },
            ApiError::UserNotFound,
        ),
        (
            R::GetChannelName {
                connection: 1,
                channel: 4,
            },
            ApiError::ChannelNotFound,
        ),
        (
            R::GetChannelName {
                connection: 1,
                channel: -1,
            },
            ApiError::ChannelNotFound,
        ),
        (
            R::GetUsersInChannel {
                connection: 1,
                channel: 4,
            },
            ApiError::ChannelNotFound,
        ),
        (
            R::GetChannelDescription {
                connection: 1,
                channel: 4,
            },
            ApiError::ChannelNotFound,
        ),
        (
            R::FindChannelByName {
                connection: 1,
                name: "Nowhere".into(),
            },
            ApiError::ChannelNotFound,
        ),
        (
            R::GetAllUsers { connection: 2 },
            ApiError::ConnectionNotFound,
        ),
        (
            R::IsConnectionSynchronized { connection: 0 },
            ApiError::ConnectionNotFound,
        ),
        (
            R::GetServerHash { connection: -3 },
            ApiError::ConnectionNotFound,
        ),
    ] {
        assert_eq!(bench.ask(request.clone()), error(expected), "{request:?}");
    }
}

#[test]
fn a_connection_without_its_own_session_is_unsynchronised() {
    let bench = Bench::new();
    lock(&bench.server.state).session = None;
    assert_eq!(
        bench.ask(ApiRequest::IsConnectionSynchronized { connection: 1 }),
        ApiResponse::Bool(false)
    );
    for request in [
        ApiRequest::GetLocalUserId { connection: 1 },
        ApiRequest::GetAllUsers { connection: 1 },
        ApiRequest::GetServerHash { connection: 1 },
        ApiRequest::FindUserByName {
            connection: 1,
            name: "Bob".into(),
        },
    ] {
        assert_eq!(
            bench.ask(request.clone()),
            error(ApiError::ConnectionUnsynchronized),
            "{request:?}"
        );
    }
}

#[test]
fn a_text_known_only_by_its_hash_is_requested_once_and_then_answered() {
    let bench = Bench::new();
    bench.server.user(proto::UserState {
        session: Some(2),
        comment_hash: Some(vec![1, 2, 3]),
        ..Default::default()
    });
    lock(&bench.server.state).apply_channel_state(proto::ChannelState {
        channel_id: Some(5),
        description_hash: Some(vec![4, 5]),
        ..Default::default()
    });
    let comment = ApiRequest::GetUserComment {
        connection: 1,
        user: 2,
    };
    let description = ApiRequest::GetChannelDescription {
        connection: 1,
        channel: 5,
    };
    for _ in 0..3 {
        assert_eq!(
            bench.ask(comment.clone()),
            error(ApiError::UnsynchronizedBlob)
        );
        assert_eq!(
            bench.ask(description.clone()),
            error(ApiError::UnsynchronizedBlob)
        );
    }
    assert_eq!(
        *lock(&bench.server.requested),
        [(vec![2], vec![]), (vec![], vec![5])],
        "each text is asked for once"
    );
    // The server's answers: the texts without their hashes.
    bench.server.user(proto::UserState {
        session: Some(2),
        comment: Some("<b>hi</b>".into()),
        ..Default::default()
    });
    lock(&bench.server.state).apply_channel_state(proto::ChannelState {
        channel_id: Some(5),
        description: Some("Raid rules".into()),
        ..Default::default()
    });
    assert_eq!(bench.ask(comment), ApiResponse::Text("<b>hi</b>".into()));
    assert_eq!(
        bench.ask(description),
        ApiResponse::Text("Raid rules".into())
    );
}

#[test]
fn local_mutes_follow_what_the_ui_is_told() {
    let bench = Bench::new();
    let muted = |user| {
        bench.ask(ApiRequest::IsUserLocallyMuted {
            connection: 1,
            user,
        })
    };
    assert_eq!(muted(2), ApiResponse::Bool(true), "muted at the sync");
    let view = |session: u32, local_mute: bool| {
        let user = lock(&bench.server.state).users[&session].clone();
        let setting = mumcord_store::PersonSetting {
            local_mute,
            ..Default::default()
        };
        EngineEvent::UserUpserted(crate::session::convert::user_view(
            &user, setting, None, None,
        ))
    };
    bench.observe(view(2, false));
    bench.observe(view(1, true));
    assert_eq!(muted(2), ApiResponse::Bool(false));
    assert_eq!(muted(1), ApiResponse::Bool(true));
}

#[test]
fn plugin_data_goes_only_to_people_on_the_connection() {
    let bench = Bench::new();
    assert_eq!(bench.sessions.server_of(1), Some(SERVER));
    assert_eq!(bench.sessions.local_user(1), Some(1));
    assert_eq!(
        bench.sessions.send_data(1, &[2], "radio", b"hi".to_vec()),
        Ok(())
    );
    assert_eq!(
        bench
            .sessions
            .send_data(1, &[2, 77], "radio", b"hi".to_vec()),
        Err(ApiError::UserNotFound)
    );
    assert_eq!(
        bench.sessions.send_data(9, &[2], "radio", b"hi".to_vec()),
        Err(ApiError::ConnectionNotFound)
    );
    assert_eq!(
        *lock(&bench.server.sent),
        vec![(vec![2], "radio".to_owned(), b"hi".to_vec())]
    );
}

#[test]
fn a_refusing_connection_sends_no_plugin_data() {
    let bench = Bench::new();
    bench
        .server
        .refusing
        .store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        bench.sessions.send_data(1, &[2], "radio", b"hi".to_vec()),
        Err(ApiError::OperationUnsupportedByServer)
    );
    assert!(lock(&bench.server.sent).is_empty());
}

#[test]
fn received_plugin_data_goes_on_without_mumcords_own_ids() {
    let bench = Bench::new();
    // Nobody listens yet: nothing to hand on.
    bench
        .sessions
        .plugin_data(SERVER, Some(2), "radio", b"early");
    let delivered: Arc<Mutex<Vec<Delivered>>> = Arc::default();
    let sink = delivered.clone();
    assert!(
        bench
            .sessions
            .data
            .set(Box::new(move |server_id, sender, data_id, data| {
                lock(&sink).push((server_id, sender, data_id, data));
            }))
            .is_ok()
    );
    bench
        .sessions
        .plugin_data(SERVER, None, "radio", b"anonymous");
    bench
        .sessions
        .plugin_data(SERVER, Some(2), crate::mumcord::DATA_ID, b"hello");
    bench.sessions.plugin_data(SERVER, Some(2), "radio", b"hi");
    assert_eq!(
        *lock(&delivered),
        vec![(SERVER, 2, "radio".to_owned(), b"hi".to_vec())]
    );
}

#[test]
fn changes_on_servers_plugins_do_not_see_are_not_reported() {
    let bench = Bench::new();
    bench.take();
    let other = 99;
    let joined = bench.server.join(3, "Carol", 1);
    bench.sessions.user_updated(other, &joined);
    let user = lock(&bench.server.state).users[&3].clone();
    bench.sessions.user_removed(other, &user);
    let channel = bench.server.channel(9, "Tavern");
    bench.sessions.channel_updated(other, &channel);
    bench.sessions.channel_removed(other, 9);
    bench.sessions.observe(
        None,
        &EngineEvent::TalkStateChanged {
            session: 2,
            talking: true,
        },
    );
    // A change that moves nobody, and channel ids upstream cannot name.
    let renamed = bench.server.user(proto::UserState {
        session: Some(2),
        comment: Some("hi".into()),
        ..Default::default()
    });
    bench.sessions.user_updated(SERVER, &renamed);
    let huge = bench.server.channel(3_000_000_000, "Huge");
    bench.sessions.channel_updated(SERVER, &huge);
    bench.sessions.channel_removed(SERVER, 3_000_000_000);
    let into_huge = bench.server.user(proto::UserState {
        session: Some(2),
        channel_id: Some(3_000_000_000),
        ..Default::default()
    });
    bench.sessions.user_updated(SERVER, &into_huge);
    assert_eq!(bench.take(), Vec::new());
}
