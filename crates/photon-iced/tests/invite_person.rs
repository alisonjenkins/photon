//! Inviting someone from a room's panel in the iced window (spec 021 T043), over the real core
//! and its in-memory back-end.
#![allow(clippy::panic)]

mod support;

use photon_api::room_access::RoomAccess;
use photon_api::room_access::WhoReads;
use photon_client::FoundUser;
use photon_client::RoomSummary;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::dialogs::DialogMsg;
use photon_iced::room_info::RoomInfoMsg;
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const BOB: &str = "@bob:example.org";

/// General's panel is open.
fn in_general(client: FakeClient) -> (Shell<FakeCore>, FakeClient) {
    in_room(client, room(GENERAL, "General"))
}

/// The panel of `general` is open.
fn in_room(client: FakeClient, general: RoomSummary) -> (Shell<FakeCore>, FakeClient) {
    let bob = FoundUser {
        user_id: BOB.to_owned(),
        display_name: Some("Bob".to_owned()),
        avatar: None,
    };
    let client = client
        .with_directory(vec![bob])
        .with_room(general, Vec::new());
    let server = client.clone();
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Room info");
    (shell, server)
}

fn type_person(shell: &mut Shell<FakeCore>, typed: &str) {
    send(shell, Message::RoomInfo(RoomInfoMsg::Person(typed.to_owned())));
    send(shell, Message::CoreChanged);
}

#[test]
fn someone_found_by_name_is_invited_with_a_click() {
    let (mut shell, server) = in_general(client());
    click(&mut shell, "Invite");
    type_person(&mut shell, "bo");
    click(&mut shell, "Bob");
    assert_eq!(server.invited(), [(GENERAL.to_owned(), BOB.to_owned())]);
    assert!(shows(&shell, "@bob:example.org is invited."));
    assert!(!shows(&shell, "Bob"), "the search was not cleared");
    click(&mut shell, "Done inviting");
    assert!(shows(&shell, "Invite"));
}

#[test]
fn a_message_goes_with_every_invite_until_one_is_done_inviting() {
    const NOTE: &str = "People you invite with a message cannot read earlier messages. Without one, they may be able to.";
    let client = client();
    client.set_access(
        GENERAL,
        RoomAccess {
            reads: Some(WhoReads::Members),
            ..RoomAccess::default()
        },
    );
    let mut general = room(GENERAL, "General");
    general.encrypted = true;
    let (mut shell, server) = in_room(client, general);
    let write = |typed: String| Message::RoomInfo(RoomInfoMsg::InviteMessage(typed));
    click(&mut shell, "Invite");
    assert!(!shows(&shell, NOTE));
    send(&mut shell, write("Join us".to_owned()));
    assert!(shows(&shell, NOTE));
    for person in ["@eve:other.org", "@dan:other.org"] {
        type_person(&mut shell, person);
        send(&mut shell, Message::RoomInfo(RoomInfoMsg::SubmitPerson));
    }
    send(&mut shell, write("x".repeat(400)));
    type_person(&mut shell, "@fay:other.org");
    send(&mut shell, Message::RoomInfo(RoomInfoMsg::SubmitPerson));
    click(&mut shell, "Done inviting");
    click(&mut shell, "Invite");
    type_person(&mut shell, "@gus:other.org");
    send(&mut shell, Message::RoomInfo(RoomInfoMsg::SubmitPerson));

    let said = Some("Join us".to_owned());
    let long = Some("x".repeat(300));
    assert_eq!(server.invite_messages(), [said.clone(), said, long, None]);
}

#[test]
fn people_one_knows_are_found_even_if_the_server_does_not_list_them() {
    let person = |user_id: &str, name: &str| FoundUser {
        user_id: user_id.to_owned(),
        display_name: Some(name.to_owned()),
        avatar: None,
    };
    let boris = person("@boris:other.org", "Boris");
    let named = serde_json::json!({ "displayname": "Bodil" });
    let client = client()
        .with_known_people(vec![boris])
        .with_fetched_people(vec![person("@ambo:other.org", "Ambo")])
        .with_friend("@friend:other.org")
        .with_profile("@friend:other.org", named.as_object().cloned().unwrap_or_default());
    let (mut shell, _) = in_general(client);
    click(&mut shell, "Invite");
    type_person(&mut shell, "bo");
    for name in ["Boris", "Bob", "Ambo", "Bodil"] {
        assert!(shows(&shell, name), "{name} is not found");
    }
}

#[test]
fn a_whole_id_is_invited_with_enter() {
    let (mut shell, server) = in_general(client());
    click(&mut shell, "Invite");
    send(&mut shell, Message::RoomInfo(RoomInfoMsg::SubmitPerson));
    assert!(server.invited().is_empty(), "blank text invited someone");
    type_person(&mut shell, "@eve:other.org");
    send(&mut shell, Message::RoomInfo(RoomInfoMsg::SubmitPerson));
    let invited = [(GENERAL.to_owned(), "@eve:other.org".to_owned())];
    assert_eq!(server.invited(), invited);
}

#[test]
fn an_account_that_may_not_invite_is_not_offered_to() {
    let (shell, _) = in_general(client().without_inviting(GENERAL));
    assert!(shows(&shell, "Room info") && !shows(&shell, "Invite"));
}

#[test]
fn start_chat_takes_the_search_from_the_panel() {
    let (mut shell, _) = in_general(client());
    click(&mut shell, "Invite");
    send(&mut shell, Message::Dialog(DialogMsg::OpenStartDm));
    send(&mut shell, Message::Dialog(DialogMsg::Cancel));
    assert!(!shows(&shell, "Done inviting"));
}

#[test]
fn the_search_says_what_someone_invited_gets_to_read() {
    const NOTE: &str = "People you invite can read only what is sent after they join.";
    let client = client();
    client.set_access(
        GENERAL,
        RoomAccess {
            reads: Some(WhoReads::SinceJoined),
            ..RoomAccess::default()
        },
    );
    let (mut shell, _) = in_general(client);
    assert!(!shows(&shell, NOTE), "nobody is being invited yet");
    click(&mut shell, "Invite");
    assert!(shows(&shell, NOTE));
}

#[test]
fn someone_already_there_is_said_to_be_and_cannot_be_picked() {
    let bob = photon_client::RoomMember {
        user_id: BOB.to_owned(),
        display_name: Some("Bob".to_owned()),
        avatar: None,
        power_level: 0,
    };
    let (mut shell, server) = in_general(client().with_members(GENERAL, vec![bob]));
    click(&mut shell, "Invite");
    type_person(&mut shell, "bo");
    assert!(shows(&shell, "In the room"));
    click(&mut shell, "Bob");
    assert!(server.invited().is_empty(), "they were invited again");
}

#[test]
fn someone_just_invited_is_marked_in_the_next_search() {
    let (mut shell, _) = in_general(client());
    click(&mut shell, "Invite");
    type_person(&mut shell, "bo");
    assert!(!shows(&shell, "Invited"));
    click(&mut shell, "Bob");
    type_person(&mut shell, "bo");
    assert!(shows(&shell, "Invited"));
}
