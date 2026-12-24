//! Who has read a message, in the iced window.

mod support;

use photon_api::RoomId;
use photon_client::ItemBody;
use photon_client::Reader;
use photon_iced::shell::Message;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

#[test]
fn a_message_shows_who_read_up_to_it_and_counts_the_rest() {
    let mut read = message_from_bob("m1", "hello");
    if let ItemBody::Event(event) = &mut read.body {
        event.readers = ["Zoe", "Yan", "Xia", "Wen", "Vic", "Uma", "Tom"]
            .iter()
            .map(|name| Reader {
                user_id: format!("@{name}:example.org"),
                display_name: Some((*name).to_owned()),
                avatar: None,
            })
            .collect();
    }
    let mut shell = shell(client().with_room(room(GENERAL, "General"), vec![read]));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Z"), "the latest reader has no face");
    assert!(shows(&shell, "+2"), "the rest are not counted");
}
