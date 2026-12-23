//! Choosing how a room notifies on its panel in the iced window (spec 021 R7), over the real
//! core and its in-memory back-end.

mod support;

use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use photon_iced::room_info::RoomInfoMsg;
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const FAILED: &str = "The notification choice could not be saved. The log has details.";

fn in_general() -> (Shell<FakeCore>, FakeClient) {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let server = client.clone();
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Room info");
    (shell, server)
}

#[test]
fn each_choice_is_offered_and_the_default_says_what_it_is() {
    let (shell, _) = in_general();
    for choice in [
        "Default (all messages)",
        "All messages",
        "Mentions and keywords",
        "Mute",
    ] {
        assert!(shows(&shell, choice), "{choice} is not offered");
    }
}

#[test]
fn a_refused_choice_is_said_and_a_kept_one_is_not() {
    let (mut shell, server) = in_general();
    server.fail_next(Operation::SetRoomNotify, "no");
    click(&mut shell, "Mute");
    assert!(shows(&shell, FAILED));
    click(&mut shell, "Mute");
    assert!(!shows(&shell, FAILED));
    send(&mut shell, Message::RoomInfo(RoomInfoMsg::Read(true)));
    assert!(!shows(&shell, FAILED));
}
