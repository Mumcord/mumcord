//! Following and listening to channels against the fake server: what the client asks the
//! server for, how it waits for the answer, and what it stores and reports.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::{permissions, proto};

use crate::chat::test_support::{ExpectWhere, connect};
use crate::session::ErrorKind;
use crate::test_server::{Connected, OWN_SESSION, Welcome};
use crate::{EngineEvent, ListenedChannelView};

const LOBBY: u32 = 1;
const MUSIC: u32 = 2;
const LOCKED: u32 = 3;

fn welcome() -> Welcome {
    Welcome::default()
        .channel(LOBBY, 0, "Lobby")
        .channel(MUSIC, 0, "Music")
        .channel(LOCKED, 0, "Locked")
}

fn own_state(add: &[u32], remove: &[u32]) -> proto::UserState {
    proto::UserState {
        session: Some(OWN_SESSION),
        listening_channel_add: add.to_vec(),
        listening_channel_remove: remove.to_vec(),
        ..Default::default()
    }
}

/// The server confirms or ends listeners of the user.
fn grant(c: &Connected, channels: &[u32]) {
    c.server
        .send(MessageType::UserState, &own_state(channels, &[]));
}

fn revoke(c: &Connected, channels: &[u32]) {
    c.server
        .send(MessageType::UserState, &own_state(&[], channels));
}

/// The client's next request to add listeners.
fn listen_request(c: &Connected) -> Vec<u32> {
    let mut asked = c
        .server
        .expect_where::<proto::UserState>(MessageType::UserState, |u| {
            !u.listening_channel_add.is_empty()
        })
        .listening_channel_add;
    asked.sort_unstable();
    asked
}

fn unlisten_request(c: &Connected) -> Vec<u32> {
    c.server
        .expect_where::<proto::UserState>(MessageType::UserState, |u| {
            !u.listening_channel_remove.is_empty()
        })
        .listening_channel_remove
}

/// The next listener volume marker the client sent: channel and volume.
fn marker(c: &Connected) -> (u32, f32) {
    let state = c
        .server
        .expect_where::<proto::UserState>(MessageType::UserState, |u| {
            !u.listening_volume_adjustment.is_empty()
        });
    let adjustment = &state.listening_volume_adjustment[0];
    (
        adjustment.listening_channel.unwrap_or_default(),
        adjustment.volume_adjustment.unwrap_or_default(),
    )
}

fn deny(c: &Connected, kind: proto::permission_denied::DenyType, channel: Option<u32>) {
    c.server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            permission: Some(permissions::LISTEN),
            channel_id: channel,
            r#type: Some(kind as i32),
            ..Default::default()
        },
    );
}

fn rights(c: &Connected, channel: u32, bits: u32) {
    c.server.send(
        MessageType::PermissionQuery,
        &proto::PermissionQuery {
            channel_id: Some(channel),
            permissions: Some(bits),
            flush: None,
        },
    );
}

async fn followed(c: &mut Connected) -> Vec<u32> {
    let mut ids = c
        .event(|e| match e {
            EngineEvent::FollowedChannelsChanged(ids) => Some(ids),
            _ => None,
        })
        .await;
    ids.sort_unstable();
    ids
}

async fn listened(c: &mut Connected) -> Vec<ListenedChannelView> {
    c.event(|e| match e {
        EngineEvent::ListenedChannelsChanged(views) => Some(views),
        _ => None,
    })
    .await
}

async fn listened_now(c: &mut Connected, want: impl Fn(&[ListenedChannelView]) -> bool) {
    c.event(|e| match e {
        EngineEvent::ListenedChannelsChanged(views) if want(&views) => Some(()),
        _ => None,
    })
    .await;
}

fn view(channel_id: u32, volume_percent: u8, lower_while_talking: bool) -> ListenedChannelView {
    ListenedChannelView {
        channel_id,
        volume_percent,
        lower_while_talking,
    }
}

async fn ended(c: &mut Connected) -> (u32, String) {
    c.event(|e| match e {
        EngineEvent::ListenEnded {
            channel_id,
            channel_name,
        } => Some((channel_id, channel_name)),
        _ => None,
    })
    .await
}

/// Listens to `channel`, with the server confirming.
async fn listen(c: &mut Connected, channel: u32) {
    let engine = c.engine.clone();
    let id = c.server_id;
    let task = tokio::spawn(async move { engine.channel_listen(id, channel).await });
    assert_eq!(listen_request(c), vec![channel]);
    grant(c, &[channel]);
    task.await.expect("task").expect("listen");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn following_asks_for_a_silent_listener_and_remembers_the_channel() {
    let mut c = connect(welcome(), "Me").await;
    let id = c.server_id;
    let engine = c.engine.clone();
    let task = tokio::spawn(async move { engine.channel_follow(id, LOBBY).await });
    assert_eq!(listen_request(&c), vec![LOBBY]);
    grant(&c, &[LOBBY]);
    task.await.expect("task").expect("follow");
    // Servers with listener volumes keep the followed channel silent.
    assert_eq!(marker(&c), (LOBBY, 0.0));
    assert_eq!(followed(&mut c).await, vec![LOBBY]);

    // Already a listener: stored again without asking the server.
    c.engine.channel_follow(id, LOBBY).await.expect("again");
    assert_eq!(followed(&mut c).await, vec![LOBBY]);

    c.engine.channel_unfollow(id, LOBBY).expect("unfollow");
    assert_eq!(unlisten_request(&c), vec![LOBBY]);
    assert_eq!(followed(&mut c).await, Vec::<u32>::new());

    for result in [
        c.engine.channel_follow(id, 99).await,
        c.engine.channel_unfollow(id, 99),
        c.engine.channel_listen(id, 99).await,
        c.engine.channel_unlisten(id, 99),
        c.engine.channel_set_listen_volume(id, 99, 50, true),
        c.engine.channel_set_listen_lowering(id, 99, true),
    ] {
        assert_eq!(result.expect_err("an error").kind, ErrorKind::NotFound);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_servers_refusal_or_silence_fails_the_request() {
    use proto::permission_denied::DenyType;
    let c = connect(welcome(), "Me").await;
    let id = c.server_id;
    let follow = |channel| {
        let engine = c.engine.clone();
        tokio::spawn(async move { engine.channel_follow(id, channel).await })
    };

    let task = follow(LOBBY);
    listen_request(&c);
    deny(&c, DenyType::ChannelListenerLimit, None);
    let error = task.await.expect("task").expect_err("an error");
    assert_eq!(error.kind, ErrorKind::ListenerLimitReached);

    let task = follow(MUSIC);
    listen_request(&c);
    // A denial for another channel is not the answer.
    deny(&c, DenyType::Permission, Some(LOBBY));
    deny(&c, DenyType::Permission, Some(MUSIC));
    let error = task.await.expect("task").expect_err("an error");
    assert_eq!(error.kind, ErrorKind::PermissionDenied);

    // No answer at all.
    let task = follow(LOBBY);
    listen_request(&c);
    let error = task.await.expect("task").expect_err("an error");
    assert_eq!(error.kind, ErrorKind::Internal);

    let task = follow(MUSIC);
    listen_request(&c);
    c.engine.disconnect(id);
    let error = task.await.expect("task").expect_err("an error");
    assert_eq!(error.kind, ErrorKind::NotConnected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn old_servers_and_forbidden_channels_are_refused_up_front() {
    let old = Welcome {
        version_v2: (1u64 << 48) | (3u64 << 32),
        ..welcome()
    };
    let c = connect(old, "Me").await;
    let id = c.server_id;
    for result in [
        c.engine.channel_follow(id, LOBBY).await,
        c.engine.channel_listen(id, LOBBY).await,
        c.engine.channel_follow_all(id).await.map(|_| ()),
    ] {
        assert_eq!(result.expect_err("an error").kind, ErrorKind::ServerTooOld);
    }

    let mut c = connect(welcome(), "Me").await;
    rights(&c, LOCKED, permissions::ENTER);
    c.event(|e| match e {
        EngineEvent::ChannelsUpserted(v) if v.iter().any(|ch| ch.id == LOCKED) => Some(()),
        _ => None,
    })
    .await;
    let error = c
        .engine
        .channel_follow(c.server_id, LOCKED)
        .await
        .expect_err("an error");
    assert_eq!(error.kind, ErrorKind::PermissionDenied);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listening_plays_a_channel_and_keeps_the_listener_for_follow() {
    let mut c = connect(welcome(), "Me").await;
    let id = c.server_id;
    listen(&mut c, LOBBY).await;
    // A listened channel is marked audible on the server.
    assert_eq!(marker(&c), (LOBBY, 1.0));
    listened_now(&mut c, |v| v == [view(LOBBY, 100, true)]).await;

    assert_eq!(
        c.engine
            .channel_set_listen_volume(id, LOBBY, 151, true)
            .expect_err("an error")
            .kind,
        ErrorKind::InvalidInput
    );
    c.engine
        .channel_set_listen_volume(id, LOBBY, 80, true)
        .expect("volume");
    assert_eq!(listened(&mut c).await, vec![view(LOBBY, 80, true)]);
    c.engine
        .channel_set_listen_lowering(id, LOBBY, false)
        .expect("lowering");
    assert_eq!(listened(&mut c).await, vec![view(LOBBY, 80, false)]);
    // Remembered for a channel that is not listened to, without an event.
    c.engine
        .channel_set_listen_volume(id, MUSIC, 40, false)
        .expect("volume of another channel");
    c.engine
        .channel_set_listen_lowering(id, MUSIC, false)
        .expect("lowering of another channel");
    c.engine.listen_set_lowered_level(0.5);

    // Follow uses the listener that is already there; unfollowing keeps it for Listen.
    c.engine.channel_follow(id, LOBBY).await.expect("follow");
    assert_eq!(followed(&mut c).await, vec![LOBBY]);
    c.engine.channel_unfollow(id, LOBBY).expect("unfollow");
    assert_eq!(followed(&mut c).await, Vec::<u32>::new());

    c.engine.channel_unlisten(id, LOBBY).expect("unlisten");
    assert_eq!(unlisten_request(&c), vec![LOBBY]);
    revoke(&c, &[LOBBY]);
    listened_now(&mut c, <[ListenedChannelView]>::is_empty).await;

    // Unlistening a followed channel keeps the listener, silent again.
    listen(&mut c, MUSIC).await;
    // The volume was not saved, the lowering was.
    listened_now(&mut c, |v| v == [view(MUSIC, 100, false)]).await;
    c.engine.channel_follow(id, MUSIC).await.expect("follow");
    c.engine.channel_unlisten(id, MUSIC).expect("unlisten");
    assert_eq!(marker(&c), (MUSIC, 1.0));
    assert_eq!(marker(&c), (MUSIC, 0.0));
    listened_now(&mut c, <[ListenedChannelView]>::is_empty).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listened_channel_that_can_no_longer_be_heard_ends() {
    let mut c = connect(welcome(), "Me").await;
    // The Listen right is taken away: the client removes the listener itself.
    listen(&mut c, LOBBY).await;
    listened_now(&mut c, |v| !v.is_empty()).await;
    rights(&c, LOBBY, permissions::ENTER);
    assert_eq!(ended(&mut c).await, (LOBBY, "Lobby".to_owned()));
    assert_eq!(unlisten_request(&c), vec![LOBBY]);

    // The server drops the listener although Listen is on.
    listen(&mut c, MUSIC).await;
    listened_now(&mut c, |v| v.iter().any(|l| l.channel_id == MUSIC)).await;
    revoke(&c, &[MUSIC]);
    assert_eq!(ended(&mut c).await, (MUSIC, "Music".to_owned()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listened_channels_are_restored_after_a_reconnect_or_reported() {
    let mut c = connect(welcome(), "Me").await;
    let id = c.server_id;
    listen(&mut c, LOBBY).await;
    listened_now(&mut c, |v| !v.is_empty()).await;

    let reconnect = async |c: &mut Connected| {
        c.engine.disconnect(id);
        c.engine.connect(id, None).expect("connect");
        c.event(|e| matches!(e, EngineEvent::ServerSynced(_)).then_some(()))
            .await;
    };

    // The server takes the listener back: it is marked audible again.
    reconnect(&mut c).await;
    grant(&c, &[LOBBY]);
    assert_eq!(marker(&c), (LOBBY, 1.0));

    // The server does not: the UI is told how many were refused.
    reconnect(&mut c).await;
    let count = c
        .event(|e| match e {
            EngineEvent::ListenRestoreFailed { count } => Some(count),
            _ => None,
        })
        .await;
    assert_eq!(count, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn follow_all_asks_once_and_sums_up_the_answers() {
    use proto::permission_denied::DenyType;
    let welcome = welcome().channel(4, 0, "Talk").channel(5, 0, "Quiet");
    let mut c = connect(welcome, "Me").await;
    let id = c.server_id;
    // No entry to the locked channel, and Quiet is listened to already.
    rights(&c, LOCKED, permissions::LISTEN);
    grant(&c, &[5]);
    c.event(|e| match e {
        EngineEvent::ChannelsUpserted(v) if v.iter().any(|ch| ch.id == LOCKED) => Some(()),
        _ => None,
    })
    .await;

    let engine = c.engine.clone();
    let task = tokio::spawn(async move { engine.channel_follow_all(id).await });
    assert_eq!(listen_request(&c), vec![LOBBY, MUSIC, 4]);
    grant(&c, &[LOBBY]);
    deny(&c, DenyType::Permission, Some(MUSIC));
    deny(&c, DenyType::ChannelListenerLimit, None);
    let summary = task.await.expect("task").expect("follow all");
    assert_eq!(
        (
            summary.followed,
            summary.limit_reached,
            summary.not_allowed,
            summary.no_answer
        ),
        (2, 1, 2, 0)
    );
    assert_eq!(marker(&c), (LOBBY, 0.0));
    assert_eq!(followed(&mut c).await, vec![LOBBY, 5]);

    // Listen keeps Quiet's listener; only the Lobby's goes.
    c.engine.channel_listen(id, 5).await.expect("listen");
    c.engine.channel_unfollow_all(id).expect("unfollow all");
    assert_eq!(unlisten_request(&c), vec![LOBBY]);
    assert_eq!(followed(&mut c).await, Vec::<u32>::new());
}
