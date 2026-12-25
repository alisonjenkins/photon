//! What links lead to, under the messages of the iced window.

mod support;

use photon_api::RoomId;
use photon_client::LinkedPage;
use photon_client::RoomSummary;
use photon_core::FakeCore;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const PLAIN: &str = "!plain:example.org";
const SECRET: &str = "!secret:example.org";
const FILM: &str = "https://example.org/film";

/// A signed-in shell with two rooms that link to the same page; the second is encrypted.
fn signed_in() -> Shell<FakeCore> {
    let said = || vec![message_from_bob("m1", &format!("watch {FILM}"))];
    let secret = RoomSummary {
        encrypted: true,
        ..room(SECRET, "Secret")
    };
    let client = client()
        .with_room(room(PLAIN, "Plain"), said())
        .with_room(secret, said());
    let page = LinkedPage {
        title: "A film".to_owned(),
        site: Some("Example films".to_owned()),
        description: Some("Two people and a boat".to_owned()),
        picture: None,
    };
    client.set_page(FILM, page);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

fn open(shell: &mut Shell<FakeCore>, room: &str) {
    send(shell, Message::OpenRoom(RoomId::new(room)));
    // The first wake shows the messages and looks the link up; the next shows the card.
    send(shell, Message::CoreChanged);
    send(shell, Message::CoreChanged);
}

#[test]
fn a_link_shows_the_page_it_leads_to_except_in_an_encrypted_room() {
    let mut shell = signed_in();
    open(&mut shell, PLAIN);
    for words in ["A film", "Example films", "Two people and a boat", "example.org"] {
        assert!(shows(&shell, words), "the card does not show {words:?}");
    }
    open(&mut shell, SECRET);
    assert!(!shows(&shell, "A film"), "an encrypted room's link was looked up");
}
