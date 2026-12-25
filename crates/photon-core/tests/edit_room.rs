//! Changing a room from its panel (spec 021 T044), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::edit_room::{EditRoomApi, RoomEdit, RoomEditFailure};
use photon_api::keeping::KeepFor;
use photon_api::room_access::{JoinChoice, RoomAccess, WhoJoins, WhoReads};
use photon_api::moderation::RoomRole;
use photon_api::room_info::{RoomInfoApi, RoomInfoVm};
use photon_api::room_rules::{Needs, RoomAction, RoomRule};
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SignedIn};
use photon_client::{RoomLevels, RoomPowers};
use photon_client::fake::{FakeClient, Operation};
use photon_core::{Core, FakeCore, FakePort};
use support::{SECRET, USER, block_on, fake_client, room_summary, signed_in};

const GAMES: &str = "!games:example.org";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\0IEND\xaeB`\x82";

fn opened(edit_room: bool) -> (FakeCore, Session<SignedIn>, FakeClient, FakePort) {
    let mut room = room_summary(GAMES);
    room.powers = RoomPowers {
        edit_room,
        ..RoomPowers::default()
    };
    let client = fake_client().with_room(room, Vec::new());
    client.set_topic(GAMES, "Friday night");
    let port = FakePort::new(client.clone());
    let (core, entry) = Core::new(port.clone());
    let session = signed_in(&core, entry, USER, SECRET);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let read = core.open_room_info(&session, RoomId::new(GAMES));
    assert!(block_on(read.expect("the panel opens")));
    port.take_requests();
    (core, session, client, port)
}

fn panel(core: &FakeCore) -> RoomInfoVm {
    core.room_info()
        .snapshot()
        .as_ref()
        .clone()
        .unwrap_or_else(|| panic!("no panel is open"))
}

fn rule(core: &FakeCore, action: RoomAction) -> RoomRule {
    panel(core)
        .rules
        .iter()
        .find(|rule| rule.action == action)
        .cloned()
        .unwrap_or_else(|| panic!("{action:?} has no rule"))
}

fn name(name: &str) -> RoomEdit {
    RoomEdit::Name(name.to_owned())
}

fn topic(topic: &str) -> RoomEdit {
    RoomEdit::Topic(topic.to_owned())
}

#[test]
fn a_new_name_topic_and_picture_reach_the_room() {
    let (core, session, _, _) = opened(true);
    let edits = vec![
        name(" Games "),
        topic("Saturday\nat eight"),
        RoomEdit::Picture(PNG.to_vec()),
    ];
    let save = core.edit_room(&session, edits).expect("it is saved");
    assert!(panel(&core).saving);
    assert!(
        core.edit_room(&session, vec![name("Other")]).is_none(),
        "two saves at once"
    );
    assert!(block_on(save));
    assert!(!panel(&core).saving && panel(&core).save_failure.is_none());

    assert!(block_on(core.follow_room_info().expect("it is followed")));
    let now = panel(&core);
    assert_eq!(&*now.name, "Games");
    assert_eq!(now.topic.as_deref(), Some("Saturday\nat eight"));
    assert!(now.avatar.is_some());
}

#[test]
fn what_did_not_change_is_not_sent() {
    let (core, session, _, port) = opened(true);
    let edits = vec![name(GAMES), topic("Friday night "), RoomEdit::NoPicture];
    assert!(block_on(core.edit_room(&session, edits).expect("it ends")));
    assert!(port.take_requests().is_empty());
}

#[test]
fn an_edit_without_the_power_or_of_no_picture_is_refused_unsent() {
    let (core, session, _, port) = opened(false);
    assert!(core.edit_room(&session, vec![name("Mine")]).is_none());
    assert_eq!(panel(&core).save_failure, Some(RoomEditFailure::NotAllowed));

    let (core, session, _, port2) = opened(true);
    let text = RoomEdit::Picture(b"hello".to_vec());
    assert!(core.edit_room(&session, vec![name("Mine"), text]).is_none());
    assert_eq!(
        panel(&core).save_failure,
        Some(RoomEditFailure::NotAPicture)
    );
    assert!(!panel(&core).saving);
    assert!(port.take_requests().is_empty() && port2.take_requests().is_empty());
}

#[test]
fn a_failed_save_stops_says_so_and_can_be_tried_again() {
    let (core, session, client, port) = opened(true);
    client.fail_next(Operation::EditRoom, "no");
    let edits = vec![name("Games"), topic("")];
    let save = core.edit_room(&session, edits.clone()).expect("it is sent");
    assert!(!block_on(save));
    assert_eq!(panel(&core).save_failure, Some(RoomEditFailure::Failed));
    assert_eq!(
        port.take_requests(),
        ["edit_room"],
        "it went on after failing"
    );

    assert!(block_on(
        core.edit_room(&session, edits).expect("it is sent")
    ));
    assert_eq!(panel(&core).save_failure, None);
    assert!(block_on(core.follow_room_info().expect("it is followed")));
    assert_eq!(panel(&core).topic, None);
}

#[test]
fn nothing_is_saved_without_an_open_panel() {
    let (core, session, _, _) = opened(true);
    core.close_room_info();
    assert!(core.edit_room(&session, vec![name("Mine")]).is_none());
}

#[test]
fn who_may_join_and_read_is_shown_and_changed() {
    let (core, session, _, port) = opened(true);
    let access = panel(&core).access.expect("the room was read");
    assert_eq!(access.joins, WhoJoins::Chosen(JoinChoice::Invited));
    assert_eq!(access.reads, Some(WhoReads::Members));

    let edits = vec![
        RoomEdit::Joins(JoinChoice::Asking),
        RoomEdit::Reads(WhoReads::SinceJoined),
        RoomEdit::Joins(JoinChoice::Invited),
        RoomEdit::Reads(WhoReads::Members),
    ];
    assert!(block_on(core.edit_room(&session, edits).expect("it ends")));
    assert_eq!(
        port.take_requests(),
        ["edit_room", "edit_room"],
        "what the room already was is not sent"
    );
    assert!(block_on(core.follow_room_info().expect("it is followed")));
    let access = panel(&core).access.expect("the room was read");
    assert_eq!(access.joins, WhoJoins::Chosen(JoinChoice::Asking));
    assert_eq!(access.reads, Some(WhoReads::SinceJoined));
}

#[test]
fn a_room_open_to_spaces_can_be_made_invite_only() {
    let (core, session, client, _) = opened(true);
    client.set_access(
        GAMES,
        RoomAccess {
            joins: WhoJoins::SpaceMembers,
            reads: None,
            takes_requests: true,
            takes_spaces: true,
            keeps: None,
        },
    );
    assert!(block_on(core.follow_room_info().expect("it is followed")));
    let edits = vec![RoomEdit::Joins(JoinChoice::Invited)];
    assert!(block_on(core.edit_room(&session, edits).expect("it ends")));
    assert!(block_on(core.follow_room_info().expect("it is followed")));
    let access = panel(&core).access.expect("the room was read");
    assert_eq!(access.joins, WhoJoins::Chosen(JoinChoice::Invited));
    assert_eq!(access.reads, None, "an unknown rule is not worded as another");
}

#[test]
fn who_gets_in_is_not_changed_without_the_power() {
    let (core, session, _, port) = opened(false);
    for edit in [
        RoomEdit::Joins(JoinChoice::Anyone),
        RoomEdit::Reads(WhoReads::Anyone),
        RoomEdit::Keeps(KeepFor::Day),
    ] {
        assert!(core.edit_room(&session, vec![edit]).is_none());
        assert_eq!(panel(&core).save_failure, Some(RoomEditFailure::NotAllowed));
    }
    assert!(port.take_requests().is_empty());
}

#[test]
fn the_members_of_a_space_that_holds_the_room_are_let_in_and_kept_out_again() {
    const CLUB: &str = "!club:example.org";
    const GONE: &str = "!gone:example.org";
    let (core, session, client, port) = opened(true);
    let club = photon_client::RoomSummary {
        kind: photon_client::RoomKind::Space {
            children: vec![GAMES.to_owned()],
        },
        display_name: "Club".to_owned(),
        ..room_summary(CLUB)
    };
    let _client = client.with_room(club, Vec::new());
    let shown = |core: &FakeCore| {
        let spaces = panel(core).spaces;
        spaces
            .iter()
            .map(|one| (one.name.as_deref().map(str::to_owned), one.let_in))
            .collect::<Vec<_>>()
    };
    let followed = |core: &FakeCore| {
        assert!(block_on(core.follow_room_info().expect("it is followed")));
        shown(core)
    };
    let let_in = |spaces: &[&str]| {
        let spaces = spaces.iter().copied().map(RoomId::new).collect();
        block_on(
            core.edit_room(&session, vec![RoomEdit::JoinsFrom(spaces)])
                .expect("it ends"),
        )
    };
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let read = core.open_room_info(&session, RoomId::new(GAMES));
    assert!(block_on(read.expect("the panel opens")));
    let club = || Some("Club".to_owned());
    assert_eq!(shown(&core), [(club(), false)]);

    assert!(let_in(&[GONE, CLUB]));
    assert_eq!(followed(&core), [(club(), true), (None, true)]);
    let access = panel(&core).access.expect("the room was read");
    assert_eq!(access.joins, WhoJoins::SpaceMembers);

    port.take_requests();
    assert!(let_in(&[CLUB, GONE]), "nothing to save is no failure");
    assert!(!port.take_requests().contains(&"edit_room"));

    assert!(let_in(&[]));
    assert_eq!(followed(&core), [(club(), false)]);
    let access = panel(&core).access.expect("the room was read");
    assert_eq!(access.joins, WhoJoins::Chosen(JoinChoice::Invited));
}

#[test]
fn an_action_is_given_to_another_role() {
    let (core, session, _, port) = opened(true);
    assert_eq!(
        rule(&core, RoomAction::Invite).needs,
        Needs::Role(RoomRole::Member)
    );
    let edits = vec![
        RoomEdit::Needs(RoomAction::Invite, RoomRole::Moderator),
        RoomEdit::Needs(RoomAction::Ban, RoomRole::Moderator),
    ];
    assert!(block_on(core.edit_room(&session, edits).expect("it ends")));
    assert_eq!(
        port.take_requests(),
        ["edit_room"],
        "banning already needs a moderator"
    );
    assert!(block_on(core.follow_room_info().expect("it is followed")));
    assert_eq!(
        rule(&core, RoomAction::Invite).needs,
        Needs::Role(RoomRole::Moderator)
    );
    assert_eq!(
        rule(&core, RoomAction::SendMessages).needs,
        Needs::Role(RoomRole::Member),
        "another action changed too"
    );
}

#[test]
fn a_role_that_is_not_offered_is_refused_unsent() {
    let (core, session, client, port) = opened(true);
    client.set_levels(
        GAMES,
        RoomLevels {
            own: 50,
            everyone: 0,
            needed: vec![(RoomAction::Ban, 100), (RoomAction::Invite, 0)],
        },
    );
    assert!(block_on(core.follow_room_info().expect("it is followed")));
    port.take_requests();
    for (action, role) in [
        (RoomAction::Ban, RoomRole::Moderator),
        (RoomAction::Invite, RoomRole::Admin),
    ] {
        let edits = vec![RoomEdit::Needs(action, role)];
        assert!(core.edit_room(&session, edits).is_none(), "{action:?}");
        assert_eq!(panel(&core).save_failure, Some(RoomEditFailure::NotAllowed));
    }
    assert!(port.take_requests().is_empty());
}

#[test]
fn how_long_messages_last_is_shown_and_changed_where_the_homeserver_does_it() {
    let (core, session, client, port) = opened(true);
    let keeps = |core: &FakeCore| panel(core).access.and_then(|access| access.keeps);
    assert_eq!(keeps(&core).expect("known").asked, None);
    let edits = vec![RoomEdit::Keeps(KeepFor::Always), RoomEdit::Keeps(KeepFor::Week)];
    assert!(block_on(core.edit_room(&session, edits).expect("it ends")));
    assert_eq!(port.take_requests(), ["edit_room"], "they were kept already");
    assert!(block_on(core.follow_room_info().expect("it is followed")));
    assert_eq!(keeps(&core).expect("known").real, KeepFor::Week.age());

    client.set_access(GAMES, RoomAccess::default());
    assert!(block_on(core.follow_room_info().expect("it is followed")));
    port.take_requests();
    let edits = vec![RoomEdit::Keeps(KeepFor::Day)];
    assert!(block_on(core.edit_room(&session, edits).expect("it ends")));
    assert!(port.take_requests().is_empty(), "nothing would do it");
}
