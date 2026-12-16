//! The less common rule shapes of the permission grid, and the grid and lock-out check through a
//! connected engine, where the rows are the people the server knows.

use mumble_client_protocol::framing::MessageType;
use mumble_client_protocol::permissions as p;
use mumble_client_protocol::proto;

use super::{Cell, Condition, MatchReason, Person, RowSubject, Subject, Verdict, evaluate};
use crate::channel_acl::{AclGroup, AclRule, ChannelAcl};
use crate::chat::test_support::connect;
use crate::test_server::{FakeUser, OWN_SESSION, WAIT, Welcome};

fn rule(group: Option<&str>, user_id: Option<u32>, grant: u32, deny: u32) -> AclRule {
    AclRule {
        inherited: false,
        apply_here: true,
        apply_subs: true,
        user_id,
        group: group.map(str::to_owned),
        grant,
        deny,
    }
}

fn acl(channel_id: u32, rules: Vec<AclRule>, groups: Vec<AclGroup>) -> ChannelAcl {
    ChannelAcl {
        channel_id,
        inherit_acls: true,
        groups,
        rules,
        user_names: Default::default(),
    }
}

fn person(user_id: Option<u32>, in_channel: Option<bool>) -> Subject {
    Subject::Person(Person {
        user_id,
        in_channel,
        superuser: false,
    })
}

fn cell(cells: &[Cell], permission: u32) -> &Cell {
    cells
        .iter()
        .find(|c| c.permission == permission)
        .expect("cell")
}

fn verdict(channel: &ChannelAcl, subject: &Subject) -> Verdict {
    cell(&evaluate(channel, subject, false), p::MOVE).verdict
}

#[test]
fn a_rule_for_one_person_and_a_rule_for_nobody() {
    let channel = acl(5, vec![rule(None, Some(7), p::MOVE, 0)], Vec::new());
    assert_eq!(verdict(&channel, &person(Some(7), None)), Verdict::Allowed);
    assert_eq!(verdict(&channel, &person(Some(8), None)), Verdict::Denied);
    assert_eq!(verdict(&channel, &Subject::Everyone), Verdict::Denied);
    // A rule that names neither a person nor a group applies to no one.
    let empty = acl(5, vec![rule(None, None, p::MOVE, 0)], Vec::new());
    assert_eq!(verdict(&empty, &person(Some(7), None)), Verdict::Denied);
}

#[test]
fn registered_people_and_group_rows_are_auth() {
    let channel = acl(5, vec![rule(Some("auth"), None, p::MOVE, 0)], Vec::new());
    assert_eq!(verdict(&channel, &Subject::Everyone), Verdict::Denied);
    let row = evaluate(&channel, &Subject::Group("mods".into()), false);
    assert_eq!(cell(&row, p::MOVE).reason, Some(MatchReason::Registered));
    assert_eq!(verdict(&channel, &person(Some(3), None)), Verdict::Allowed);
    assert_eq!(verdict(&channel, &person(None, None)), Verdict::Denied);
}

#[test]
fn in_and_out_follow_where_the_person_is() {
    let inside = acl(5, vec![rule(Some("in"), None, p::MOVE, 0)], Vec::new());
    let row = evaluate(&inside, &person(None, Some(true)), false);
    assert_eq!(cell(&row, p::MOVE).reason, Some(MatchReason::InChannel));
    assert_eq!(
        verdict(&inside, &person(None, Some(false))),
        Verdict::Denied
    );
    let outside = acl(5, vec![rule(Some("out"), None, p::MOVE, 0)], Vec::new());
    let row = evaluate(&outside, &person(None, Some(false)), false);
    assert_eq!(cell(&row, p::MOVE).reason, Some(MatchReason::NotInChannel));
}

#[test]
fn server_groups_depend_and_stay_so_when_negated() {
    for name in ["$admins", "!$admins", "strong", "sub,1"] {
        let channel = acl(5, vec![rule(Some(name), None, p::MOVE, 0)], Vec::new());
        let row = evaluate(&channel, &person(Some(3), None), false);
        let move_cell = cell(&row, p::MOVE);
        assert_eq!(move_cell.verdict, Verdict::Depends, "{name}");
        assert!(matches!(
            move_cell.condition,
            Some(Condition::ServerGroup(_))
        ));
    }
}

#[test]
fn a_group_row_matches_only_its_own_group_and_inherited_members_count() {
    let mods = AclGroup {
        name: "mods".into(),
        inherited: true,
        inherit: true,
        inheritable: true,
        add: Vec::new(),
        remove: vec![9],
        inherited_members: vec![7, 9],
    };
    let channel = acl(5, vec![rule(Some("mods"), None, p::MOVE, 0)], vec![mods]);
    assert_eq!(
        verdict(&channel, &Subject::Group("others".into())),
        Verdict::Denied
    );
    assert_eq!(verdict(&channel, &person(Some(7), None)), Verdict::Allowed);
    // Removed here, the inherited membership does not count.
    assert_eq!(verdict(&channel, &person(Some(9), None)), Verdict::Denied);
}

#[test]
fn rules_that_do_not_reach_the_channel_are_skipped() {
    let only_subs = AclRule {
        apply_here: false,
        ..rule(Some("all"), None, p::MOVE, 0)
    };
    assert_eq!(
        verdict(&acl(5, vec![only_subs], Vec::new()), &Subject::Everyone),
        Verdict::Denied
    );
    let inherited = AclRule {
        inherited: true,
        ..rule(Some("all"), None, p::MOVE, 0)
    };
    let mut channel = acl(5, vec![inherited], Vec::new());
    assert_eq!(verdict(&channel, &Subject::Everyone), Verdict::Allowed);
    channel.inherit_acls = false;
    assert_eq!(verdict(&channel, &Subject::Everyone), Verdict::Denied);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_grid_rows_are_the_people_the_server_knows() {
    let mut welcome = Welcome::default().channel(91, 0, "Grid");
    welcome.users.push(FakeUser {
        session: 2,
        name: "Alex".into(),
        channel: 91,
        hash: Some("acl-eval-tests-alex".into()),
        user_id: Some(7),
    });
    welcome.users.push(FakeUser {
        session: 3,
        name: "Admin".into(),
        channel: 0,
        hash: Some("acl-eval-tests-admin".into()),
        user_id: Some(0),
    });
    let c = connect(welcome, "Me").await;
    let rules = acl(
        91,
        vec![
            rule(Some("in"), None, p::MOVE, 0),
            rule(None, Some(12), p::MUTE_DEAFEN, 0),
        ],
        Vec::new(),
    );
    let rows = c
        .engine
        .channel_acl_evaluate(
            c.server_id,
            &rules,
            &[
                RowSubject::Everyone,
                RowSubject::Group("mods".into()),
                RowSubject::Session(2),
                RowSubject::UserId(0),
                RowSubject::UserId(12),
                RowSubject::Session(99),
            ],
        )
        .unwrap();
    // Alex is in the channel; the SuperUser has every right; account 12 has its own rule.
    assert_eq!(cell(&rows[2], p::MOVE).verdict, Verdict::Allowed);
    assert!(rows[3].iter().all(|cell| cell.superuser));
    assert_eq!(cell(&rows[4], p::MUTE_DEAFEN).verdict, Verdict::Allowed);
    assert_eq!(cell(&rows[4], p::MOVE).verdict, Verdict::Depends);
    assert_eq!(cell(&rows[5], p::MOVE).verdict, Verdict::Depends);
    assert!(rows[0].iter().all(|cell| !cell.superuser));
    assert_eq!(rows.len(), 6);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_lock_out_check_names_the_rights_the_user_would_lose() {
    let c = connect(Welcome::default().channel(92, 0, "Locked"), "Me").await;
    let id = c.server_id;
    // The server says which rights the user holds in the channel.
    c.server.send(
        MessageType::PermissionQuery,
        &proto::PermissionQuery {
            channel_id: Some(92),
            permissions: Some(p::ENTER | p::MOVE | p::WRITE),
            flush: None,
        },
    );
    let deny_all = acl(
        92,
        vec![rule(Some("all"), None, 0, p::ENTER | p::MOVE | p::WRITE)],
        Vec::new(),
    );
    let lockout = || c.engine.channel_acl_lockout(id, &deny_all).unwrap();
    let lost = until(|| Some(lockout()).filter(|lost| !lost.is_empty())).await;
    assert_eq!(lost, vec![p::ENTER, p::MOVE, p::WRITE]);

    // Registered, the user keeps "Edit permissions"; as the SuperUser nothing is lost.
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            user_id: Some(5),
            ..Default::default()
        },
    );
    let lost = until(|| Some(lockout()).filter(|lost| !lost.contains(&p::WRITE))).await;
    assert_eq!(lost, vec![p::ENTER, p::MOVE]);
    c.server.send(
        MessageType::UserState,
        &proto::UserState {
            session: Some(OWN_SESSION),
            user_id: Some(0),
            ..Default::default()
        },
    );
    until(|| lockout().is_empty().then_some(())).await;
}

/// Polls `check` until it gives a value: the state the engine reads changes on its connection
/// task, and no event marks the moment. Fails the test after [`WAIT`].
async fn until<T>(mut check: impl FnMut() -> Option<T>) -> T {
    tokio::time::timeout(WAIT, async {
        loop {
            if let Some(value) = check() {
                return value;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("timed out waiting for the engine's state")
}
