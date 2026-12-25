//! Groups of people mentioned together (spec 021 B111), through the shell over the fakes.

mod support;

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::rooms::RoomsFailure;
use photon_client::Group;
use photon_client::fake::Operation;
use photon_client::RoomMember;
use photon_client::fake::FakeClient;
use photon_core::{FakeCore, FakePort};
use photon_iced::groups::{ADD, GroupsMsg, START, TITLE};
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, settle_hides, settle_shows, shell_with_port, shows};

const BOOKS: &str = "!books:example.org";
/// What the card says when the homeserver did not take a change.
fn refused() -> String {
    let operation = "Changing the group";
    RoomsFailure::Failed { operation }.to_string()
}

const BOB: &str = "@bob:example.org";

fn member(id: &str, name: &str) -> RoomMember {
    RoomMember {
        user_id: id.to_owned(),
        display_name: Some(name.to_owned()),
        avatar: None,
        power_level: 0,
    }
}

fn group(name: &str, members: &[&str]) -> Group {
    Group {
        name: name.to_owned(),
        members: members.iter().map(|id| (*id).to_owned()).collect(),
    }
}

/// Bob's card, opened from a room this user moderates, if they do.
fn bobs_card(moderates: bool, groups: Vec<Group>) -> (Shell<FakeCore>, FakePort) {
    let mut books = room(BOOKS, "Books");
    books.powers.moderate = moderates;
    let client: FakeClient = client()
        .with_room(books, Vec::new())
        .with_members(BOOKS, vec![member(BOB, "Bob")])
        .with_groups(BOOKS, groups);
    let (mut shell, port) = shell_with_port(client);
    support::sign_in(&mut shell);
    support::send(&mut shell, Message::OpenRoom(RoomId::new(BOOKS)));
    support::send(&mut shell, Message::OpenProfile(UserId::new(BOB)));
    (shell, port)
}

#[test]
fn a_moderator_puts_someone_in_a_group_and_takes_them_out() {
    let raiders = group("Raiders", &["@amy:example.org"]);
    let (mut shell, _port) = bobs_card(true, vec![raiders]);
    settle_shows(&mut shell, ADD);
    click(&mut shell, ADD);
    click(&mut shell, "@Raiders");
    settle_shows(&mut shell, "@Raiders ×");
    click(&mut shell, "@Raiders ×");
    settle_hides(&mut shell, "@Raiders ×");
}

#[test]
fn a_moderator_starts_a_group_and_hears_when_its_name_will_not_do() {
    let (mut shell, _port) = bobs_card(true, Vec::new());
    settle_shows(&mut shell, ADD);
    click(&mut shell, ADD);
    let typed = |name: &str| Message::Groups(GroupsMsg::Typed(name.to_owned()));
    support::send(&mut shell, typed("room"));
    click(&mut shell, START);
    settle_shows(
        &mut shell,
        "Give the group a name of up to 32 characters, other than \"room\".",
    );
    support::send(&mut shell, typed("Cooks"));
    click(&mut shell, START);
    settle_shows(&mut shell, "@Cooks ×");
}

#[test]
fn others_see_the_groups_and_change_none() {
    let (mut shell, _port) = bobs_card(false, vec![group("Raiders", &[BOB])]);
    settle_shows(&mut shell, "@Raiders");
    assert!(!shows(&shell, ADD));
}

#[test]
fn a_person_in_no_group_has_nothing_about_groups_for_those_who_cannot_change_them() {
    let (mut shell, _port) = bobs_card(false, Vec::new());
    settle_shows(&mut shell, "In Books");
    assert!(!shows(&shell, TITLE));
}

#[test]
fn a_change_the_homeserver_refuses_is_told() {
    let (mut shell, port) = bobs_card(true, vec![group("Raiders", &[BOB])]);
    settle_shows(&mut shell, "@Raiders ×");
    port.client().fail_next(Operation::Groups, "no");
    click(&mut shell, "@Raiders ×");
    settle_shows(&mut shell, &refused());
    assert!(shows(&shell, "@Raiders ×"), "still in the group");
}
