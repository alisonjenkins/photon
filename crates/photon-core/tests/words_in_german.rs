//! With German chosen, what the core says of messages, times and failures is in German. A test
//! program of its own, because the language holds for the whole program.

use photon_client::{ItemContent, MemberChange, RoomChange};
use photon_core::client_port::ClientPortError;
use photon_core::local_time::Clock;
use photon_core::present::{content_text, replies_label};
use photon_text::Language;

#[test]
fn what_the_core_says_is_in_german() {
    assert!(photon_text::speak(Language::German));

    let named = ItemContent::Room {
        change: RoomChange::Name(Some("Garten".to_owned())),
    };
    assert_eq!(content_text(&named, "Ada"), "Ada hat den Raum in Garten umbenannt");
    let invited = ItemContent::Member {
        user_id: "@bob:example.org".to_owned(),
        name: Some("Bob".to_owned()),
        change: MemberChange::Invited,
    };
    assert_eq!(content_text(&invited, "Ada"), "Ada hat Bob eingeladen");
    assert_eq!(replies_label(1), "1 Antwort");
    assert_eq!(replies_label(4), "4 Antworten");

    let clock = Clock::default();
    assert_eq!(clock.day(1_700_000_000_000), "Dienstag, 14. November 2023");

    let failed = ClientPortError::Unsupported {
        operation: "Opening the room",
    };
    assert_eq!(
        failed.to_string(),
        "In dieser Version noch nicht verfügbar: Das Öffnen des Raums"
    );
}
