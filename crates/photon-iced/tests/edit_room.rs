//! Changing a room from its panel in the iced window (spec 021 T044), over the real core and
//! its in-memory back-end.
#![allow(clippy::panic)]

mod support;

use photon_api::edit_room::RoomEdit;
use photon_api::moderation::RoomRole;
use photon_api::room_rules::RoomAction;
use photon_client::RoomPowers;
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use photon_iced::attach::{Attachments, ChosenFile};
use photon_iced::room_info::RoomInfoMsg;
use photon_iced::room_rules::RulesMsg;
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";
const INVITE_ONLY: &str = "Who can join: Only people who are invited";
const JOIN_WARNING: &str = "Anyone who finds this room will be able to join it.";

/// General's panel is open, and the file chooser hands over `file`.
fn in_general(edit_room: bool, file: &'static [u8]) -> (Shell<FakeCore>, FakeClient) {
    let mut general = room(GENERAL, "General");
    general.powers = RoomPowers {
        edit_room,
        ..RoomPowers::default()
    };
    let mut random = room(RANDOM, "Random");
    random.powers = general.powers;
    let client = client()
        .with_room(general, Vec::new())
        .with_room(random, Vec::new());
    client.set_topic(GENERAL, "Lunch");
    let server = client.clone();
    let mut shell = shell(client).with_attachments(Attachments::new(
        || Box::pin(async { Ok(None) }),
        move || {
            Box::pin(async move {
                Ok(Some(ChosenFile {
                    filename: "picture.png".to_owned(),
                    bytes: file.to_vec(),
                }))
            })
        },
    ));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Room info");
    (shell, server)
}

/// The fake back-end ends a wait for a change at once, so the test starts the next one.
fn follow(shell: &mut Shell<FakeCore>) {
    send(shell, Message::RoomInfo(RoomInfoMsg::Read(true)));
}

#[test]
fn a_new_name_is_saved_and_shown() {
    let (mut shell, _) = in_general(true, b"");
    click(&mut shell, "Edit");
    send(
        &mut shell,
        Message::RoomInfo(RoomInfoMsg::Name("Kitchen".to_owned())),
    );
    click(&mut shell, "Save");
    assert!(!shows(&shell, "Save"), "the form stayed open");
    follow(&mut shell);
    assert!(shows(&shell, "Kitchen") && shows(&shell, "Lunch"));
}

#[test]
fn a_failed_save_keeps_the_form() {
    let (mut shell, server) = in_general(true, b"");
    server.fail_next(Operation::EditRoom, "no");
    click(&mut shell, "Edit");
    send(
        &mut shell,
        Message::RoomInfo(RoomInfoMsg::Name("Kitchen".to_owned())),
    );
    click(&mut shell, "Save");
    assert!(shows(
        &shell,
        "The change could not be saved. The log has details."
    ));
    assert!(shows(&shell, "Save"), "what was typed is gone");
}

#[test]
fn a_room_the_account_may_not_change_is_read_only() {
    let (shell, _) = in_general(false, b"");
    assert!(shows(&shell, "Lunch"));
    assert!(!shows(&shell, "Edit") && !shows(&shell, "Change picture"));
}

#[test]
fn a_chosen_picture_is_set_and_can_be_removed() {
    let (mut shell, _) = in_general(true, b"\x89PNG\r\n\x1a\n\0\0\0\0IEND\xaeB`\x82");
    click(&mut shell, "Change picture");
    follow(&mut shell);
    click(&mut shell, "Remove picture");
    follow(&mut shell);
    assert!(!shows(&shell, "Remove picture"));
}

#[test]
fn a_file_that_is_no_picture_is_refused() {
    let (mut shell, _) = in_general(true, b"hello");
    click(&mut shell, "Change picture");
    assert!(shows(&shell, "Choose a PNG, JPEG, GIF or WebP picture."));
}

#[test]
fn a_picture_chosen_for_one_room_never_lands_on_the_next() {
    let (mut shell, _) = in_general(true, b"\x89PNG\r\n\x1a\n\0\0\0\0IEND\xaeB`\x82");
    send(
        &mut shell,
        Message::OpenRoom(photon_api::RoomId::new(RANDOM)),
    );
    let file = ChosenFile {
        filename: "picture.png".to_owned(),
        bytes: b"\x89PNG\r\n\x1a\n\0\0\0\0IEND\xaeB`\x82".to_vec(),
    };
    let late = RoomInfoMsg::Chosen(photon_api::RoomId::new(GENERAL), Ok(Some(file)));
    send(&mut shell, Message::RoomInfo(late));
    follow(&mut shell);
    assert!(!shows(&shell, "Remove picture"), "Random got the picture");
}

#[test]
fn letting_anyone_join_is_asked_about_first() {
    let (mut shell, _) = in_general(true, b"");
    click(&mut shell, INVITE_ONLY);
    click(&mut shell, "Anyone");
    assert!(shows(&shell, JOIN_WARNING));
    click(&mut shell, "Keep as it is");
    follow(&mut shell);
    assert!(shows(&shell, INVITE_ONLY) && !shows(&shell, JOIN_WARNING));

    click(&mut shell, "Anyone");
    click(&mut shell, "Let anyone join");
    follow(&mut shell);
    assert!(shows(&shell, "Who can join: Anyone"));
    assert!(!shows(&shell, "Let anyone join"), "the list stayed open");
}

#[test]
fn who_can_read_is_chosen_at_once() {
    let (mut shell, _) = in_general(true, b"");
    click(&mut shell, "Who can read messages: Members, from the start");
    click(&mut shell, "Members, from when they joined");
    follow(&mut shell);
    assert!(shows(
        &shell,
        "Who can read messages: Members, from when they joined"
    ));
}

#[test]
fn who_gets_in_is_only_read_without_the_power() {
    let (mut shell, _) = in_general(false, b"");
    assert!(shows(&shell, INVITE_ONLY));
    click(&mut shell, INVITE_ONLY);
    assert!(!shows(&shell, "People who ask and are let in"));
}

#[test]
fn another_rooms_panel_does_not_ask_about_the_last_ones_choice() {
    let (mut shell, _) = in_general(true, b"");
    click(&mut shell, INVITE_ONLY);
    click(&mut shell, "Anyone");
    click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);
    if !shows(&shell, INVITE_ONLY) {
        click(&mut shell, "Room info");
    }
    assert!(shows(&shell, INVITE_ONLY) && !shows(&shell, JOIN_WARNING));
}

#[test]
fn the_members_of_the_rooms_space_are_let_in_with_a_press() {
    let (mut shell, server) = in_general(true, b"");
    server.set_let_in(GENERAL, &["!club:example.org"]);
    follow(&mut shell);
    click(&mut shell, INVITE_ONLY);
    assert!(shows(&shell, "Members of these spaces can join without an invite:"));
    // It is let in, so a press keeps it out, and then nothing says it could be let in.
    click(&mut shell, "A space you are not in");
    follow(&mut shell);
    assert!(!shows(&shell, "A space you are not in"));
    assert!(shows(&shell, "People who ask and are let in"), "the list closed");
}

#[test]
fn what_a_role_may_do_is_chosen_from_the_panel() {
    let (mut shell, _) = in_general(true, b"");
    assert!(!shows(&shell, "Invite people: Everyone"));
    click(&mut shell, "What each role may do");
    click(&mut shell, "Invite people: Everyone");
    assert!(shows(&shell, "Moderators and admins"));
    // Sent, as the roles may be out of view in this window.
    let pick = RulesMsg::Pick(RoomEdit::Needs(RoomAction::Invite, RoomRole::Moderator));
    send(&mut shell, Message::RoomInfo(RoomInfoMsg::Rules(pick)));
    follow(&mut shell);
    assert!(shows(&shell, "Invite people: Moderators and admins"));
    assert!(!shows(&shell, "Admins"), "the choices stayed open");
    click(&mut shell, "What each role may do");
    assert!(!shows(&shell, "Invite people: Moderators and admins"));
}

#[test]
fn what_a_role_may_do_is_only_read_without_the_power() {
    let (mut shell, _) = in_general(false, b"");
    click(&mut shell, "What each role may do");
    click(&mut shell, "Invite people: Everyone");
    assert!(!shows(&shell, "Moderators and admins"));
}

#[test]
fn deleting_old_messages_is_asked_about_first() {
    let (mut shell, _) = in_general(true, b"");
    click(&mut shell, "Delete old messages…");
    click(&mut shell, "After 30 days");
    follow(&mut shell);
    assert!(!shows(&shell, "Old messages: deleted after 30 days"), "it was not asked");
    click(&mut shell, "Delete old messages");
    follow(&mut shell);
    assert!(shows(&shell, "Old messages: deleted after 30 days"));

    click(&mut shell, "Old messages: deleted after 30 days");
    click(&mut shell, "Keep them");
    follow(&mut shell);
    assert!(shows(&shell, "Delete old messages…"));
    assert!(!shows(&shell, "Old messages: kept"));
}
