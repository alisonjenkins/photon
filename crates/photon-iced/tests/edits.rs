//! Seeing how a message was edited in the iced window, over the real core and its in-memory
//! back-end.

mod support;

use photon_api::RoomId;
use photon_client::ItemBody;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::edits::TITLE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::EDITED;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

#[test]
fn the_edited_mark_shows_every_version_until_escape() {
    let mut said = message_from_bob("m1", "hello");
    if let ItemBody::Event(event) = &mut said.body {
        event.edited = true;
    }
    let mut shell: Shell<FakeCore> =
        shell(client().with_room(room(GENERAL, "General"), vec![said]));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, EDITED);
    assert!(shows(&shell, TITLE), "the card did not open");
    assert!(shows(&shell, "$m1 now") && shows(&shell, "$m1 first"));

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, TITLE), "the card stayed open");
}
