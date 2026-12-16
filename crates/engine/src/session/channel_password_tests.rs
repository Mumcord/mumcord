//! Channel passwords and access tokens against the fake server (FR-2.78, issues #146, #870).

use std::hash::{BuildHasher, RandomState};
use std::time::Duration;

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::{permissions, proto};

use crate::chat::test_support::connect;
use crate::test_server::{Connected, OWN_SESSION, WAIT, Welcome};
use crate::{ChannelPasswordState, ChannelPasswordView, EngineEvent, ErrorKind};

const LOCKED: u32 = 1;

/// A password made at run time, so no fixed secret sits in the tests.
fn random_password() -> String {
    format!("{:016x}", RandomState::new().hash_one(0u8))
}

fn welcome() -> Welcome {
    Welcome::default().channel(LOCKED, 0, "Vault")
}

/// Connected, with the login's own `Authenticate` taken from the server's queue.
async fn fresh() -> Connected {
    let c = connect(welcome(), "Me").await;
    let _: proto::Authenticate = c.server.expect(MessageType::Authenticate);
    c
}

fn refuse_entry(c: &Connected) {
    c.server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            permission: Some(permissions::ENTER),
            channel_id: Some(LOCKED),
            r#type: Some(proto::permission_denied::DenyType::Permission as i32),
            ..Default::default()
        },
    );
}

async fn password_state(c: &mut Connected) -> ChannelPasswordState {
    c.event(|e| match e {
        EngineEvent::ChannelPassword {
            channel_id: LOCKED,
            state,
        } => Some(state),
        _ => None,
    })
    .await
}

/// The next token list the client sends to the server.
fn tokens_sent(c: &Connected) -> Vec<String> {
    c.server
        .expect::<proto::Authenticate>(MessageType::Authenticate)
        .tokens
}

/// The stored passwords once `done` holds for them; the store is written off the async
/// threads, so the test asks until it does.
async fn passwords_when(
    c: &Connected,
    done: impl Fn(&[ChannelPasswordView]) -> bool,
) -> Vec<ChannelPasswordView> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let list = c
            .engine
            .channel_passwords(c.server_id)
            .await
            .expect("passwords");
        if done(&list) {
            return list;
        }
        assert!(tokio::time::Instant::now() < deadline, "store not updated");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_password_is_asked_for_again_and_dropped() {
    let mut c = fresh().await;
    c.engine.join_channel(c.server_id, LOCKED).expect("join");
    refuse_entry(&c);
    assert_eq!(password_state(&mut c).await, ChannelPasswordState::Required);

    let empty = c
        .engine
        .channel_join_with_password(c.server_id, LOCKED, String::new())
        .await
        .expect_err("empty");
    assert_eq!(empty.kind, ErrorKind::InvalidInput);
    let guess = random_password();
    c.engine
        .channel_join_with_password(c.server_id, LOCKED, guess.clone())
        .await
        .expect("retry");
    assert_eq!(tokens_sent(&c), vec![guess]);
    refuse_entry(&c);
    assert_eq!(password_state(&mut c).await, ChannelPasswordState::Wrong);
    // The wrong token is taken back from the server and from storage.
    assert!(tokens_sent(&c).is_empty());
    passwords_when(&c, <[_]>::is_empty).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_right_password_is_kept_with_its_channel() {
    let mut c = fresh().await;
    let password = random_password();
    c.engine
        .channel_join_with_password(c.server_id, LOCKED, password.clone())
        .await
        .expect("join");
    assert_eq!(tokens_sent(&c), vec![password]);
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            channel_id: Some(LOCKED),
            ..Default::default()
        },
    );
    assert_eq!(password_state(&mut c).await, ChannelPasswordState::Ended);
    let list = passwords_when(&c, |l| l.first().is_some_and(|p| !p.channels.is_empty())).await;
    assert_eq!(list[0].channels[0].path, vec!["Vault".to_owned()]);
    assert_eq!(list[0].channels[0].found, Some(true));

    // Renaming needs an existing entry; an empty name goes back to the default.
    assert!(
        c.engine
            .channel_password_rename(c.server_id, 5, "x".into())
            .await
            .is_err()
    );
    c.engine
        .channel_password_rename(c.server_id, 0, " Vault door ".into())
        .await
        .expect("rename");
    let list = c.engine.channel_passwords(c.server_id).await.expect("list");
    assert_eq!(list[0].label.as_deref(), Some("Vault door"));

    c.engine
        .channel_passwords_remove(c.server_id, vec![0])
        .await
        .expect("remove");
    assert!(tokens_sent(&c).is_empty());
    assert!(
        c.engine
            .channel_passwords(c.server_id)
            .await
            .expect("list")
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_access_tokens_are_trimmed_labelled_and_not_doubled() {
    let c = fresh().await;
    let empty = c
        .engine
        .access_token_add(c.server_id, "  ".into(), None)
        .await
        .expect_err("empty");
    assert_eq!(empty.kind, ErrorKind::InvalidInput);
    c.engine
        .access_token_add(c.server_id, " guild\n".into(), Some(" Guild ".into()))
        .await
        .expect("add");
    assert_eq!(tokens_sent(&c), vec!["guild".to_owned()]);
    assert!(
        c.engine
            .access_token_known(c.server_id, "guild ".into())
            .await
            .expect("known")
    );
    assert!(
        !c.engine
            .access_token_known(c.server_id, "other".into())
            .await
            .expect("known")
    );
    // A stored token stays as it is and the server is not told again.
    c.engine
        .access_token_add(c.server_id, "guild".into(), Some("Again".into()))
        .await
        .expect("again");
    c.engine
        .access_token_add(c.server_id, "second".into(), None)
        .await
        .expect("second");
    assert_eq!(
        tokens_sent(&c),
        vec!["guild".to_owned(), "second".to_owned()]
    );
    let list = c.engine.channel_passwords(c.server_id).await.expect("list");
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].label.as_deref(), Some("Guild"));
    assert_eq!(list[1].label, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_for_another_reason_ends_the_attempt() {
    let mut c = fresh().await;
    c.engine.join_channel(c.server_id, LOCKED).expect("join");
    c.server.send(
        MessageType::PermissionDenied,
        &proto::PermissionDenied {
            channel_id: Some(LOCKED),
            r#type: Some(proto::permission_denied::DenyType::ChannelFull as i32),
            ..Default::default()
        },
    );
    assert_eq!(password_state(&mut c).await, ChannelPasswordState::Ended);
}
