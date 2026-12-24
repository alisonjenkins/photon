//! Pinned messages in the iced window: the banner over the timeline, going to a pin, and
//! pinning from a message's menu.

mod support;

use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::RoomPowers;
use photon_client::RoomSummary;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::pins::HIDE_PINS;
use photon_iced::pins::PIN;
use photon_iced::pins::UNPIN;
use photon_iced::shell::Message;
use photon_iced::shell::PINS_NOT_CHANGED;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

/// Two messages on screen in General, where this account may pin, and twenty older ones.
fn rooms() -> FakeClient {
    let general = RoomSummary {
        powers: RoomPowers {
            edit_room: true,
            ..RoomPowers::default()
        },
        ..room(GENERAL, "General")
    };
    client()
        .with_room(general, vec![message_from_bob("new", "the newest")])
        .with_history(
            GENERAL,
            (0..20)
                .map(|at| message_from_bob(&format!("m{at}"), &format!("old {at}")))
                .collect(),
        )
        .with_room(room(RANDOM, "Random"), vec![message_from_bob("r1", "in random")])
}

/// A signed-in shell on `client` with General open and `events` pinned in it.
fn opened(client: &FakeClient, events: &[&str]) -> Shell<FakeCore> {
    let mut shell = shell(client.clone().with_pinned(GENERAL, events));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

#[test]
fn the_banner_shows_the_newest_pin_and_goes_to_it_then_offers_the_next() {
    let mut shell = opened(&rooms(), &["$m2", "$m4"]);
    assert!(shows(&shell, "Pinned message 1 of 2"));
    assert!(!shows(&shell, "old 4"), "the pinned message was loaded already");

    click(&mut shell, "Bob: old 4");

    assert!(shows(&shell, "old 4"), "the pinned message is not on screen");
    assert!(shows(&shell, "Pinned message 2 of 2"));
    assert!(shows(&shell, "Bob: old 2"), "the next pin is not offered");
}

#[test]
fn a_room_with_nothing_pinned_has_no_banner_and_hide_puts_one_away() {
    let mut shell = opened(&rooms(), &["$m4"]);
    assert!(shows(&shell, "Pinned message"));
    click(&mut shell, "Random");
    assert!(!shows(&shell, "Pinned message"), "another room's pin shows");
    click(&mut shell, "General");
    click(&mut shell, HIDE_PINS);
    assert!(!shows(&shell, "Pinned message"));
}

fn open_menu(shell: &mut Shell<FakeCore>) {
    click(shell, "⋯");
    click(shell, "⋯");
}

#[test]
fn a_message_is_pinned_and_unpinned_from_its_menu() {
    let mut shell = opened(&rooms(), &[]);
    open_menu(&mut shell);
    click(&mut shell, PIN);
    assert!(shows(&shell, "Bob: the newest"), "no banner for the new pin");

    // The pointer still rests on the message, so its bar is open already.
    click(&mut shell, "⋯");
    click(&mut shell, UNPIN);
    assert!(!shows(&shell, "Pinned message"), "it is still pinned");
}

#[test]
fn a_pin_the_homeserver_refuses_says_so() {
    let client = rooms();
    let mut shell = opened(&client, &[]);
    client.fail_next(Operation::SetPinned, "no");
    open_menu(&mut shell);
    click(&mut shell, PIN);
    assert!(shows(&shell, PINS_NOT_CHANGED));
}

#[test]
fn someone_without_the_power_is_not_offered_to_pin() {
    let mut shell = opened(&rooms(), &[]);
    click(&mut shell, "Random");
    open_menu(&mut shell);
    assert!(!shows(&shell, PIN));
}

#[test]
fn a_pin_sent_in_the_clear_has_the_chats_mark() {
    assert!(!shows(&opened(&rooms(), &["$m4"]), "⚠ Not encrypted"));
    let mut clear = message_from_bob("clear", "no secrets");
    if let ItemBody::Event(event) = &mut clear.body {
        event.decryption = Decryption::SentInClear;
    }
    let shell = opened(&rooms().with_history(GENERAL, vec![clear]), &["$clear"]);
    assert!(shows(&shell, "Bob: no secrets") && shows(&shell, "⚠ Not encrypted"));
}
