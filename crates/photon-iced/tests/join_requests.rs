//! Answering people who ask to join from the room panel in the iced window (spec 021 R13),
//! over the real core and its in-memory back-end.

mod support;

use photon_client::fake::FakeClient;
use photon_client::{JoinRequest, RoomPowers};
use photon_core::FakeCore;
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const BOB: &str = "@bob:example.org";

/// General's panel is open, and Bob asks to join.
fn in_general(moderate: bool) -> (Shell<FakeCore>, FakeClient) {
    let mut general = room(GENERAL, "General");
    general.powers = RoomPowers {
        moderate,
        ..RoomPowers::default()
    };
    let client = client().with_room(general, Vec::new());
    client.set_asking(
        GENERAL,
        vec![JoinRequest {
            user_id: BOB.to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
            reason: Some("I play chess".to_owned()),
        }],
    );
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
fn someone_who_asks_is_let_in() {
    let (mut shell, server) = in_general(true);
    for words in ["1 person asks to join", "Bob", BOB, "“I play chess”"] {
        assert!(shows(&shell, words), "the panel does not show {words:?}");
    }
    click(&mut shell, "Let in");
    assert_eq!(server.invited(), [(GENERAL.to_owned(), BOB.to_owned())]);
    assert!(!shows(&shell, "1 person asks to join"));
}

#[test]
fn someone_who_asks_is_refused() {
    let (mut shell, server) = in_general(true);
    click(&mut shell, "Refuse");
    assert_eq!(server.moderated().len(), 1);
    assert!(!shows(&shell, "Bob"));
}

#[test]
fn refuse_is_not_offered_without_the_power() {
    let (shell, _) = in_general(false);
    assert!(shows(&shell, "Let in") && !shows(&shell, "Refuse"));
}
