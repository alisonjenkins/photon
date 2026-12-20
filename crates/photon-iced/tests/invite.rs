//! The invite card (spec 017, T033, row 17): opening a room the account is invited to shows
//! the invite with Accept and Decline, which Tab reaches and Enter or Space presses.

mod support;

use elementium_client::Membership;
use elementium_client::fake::FakeClient;
use photon_api::RoomId;
use photon_iced::shell::Message;
use support::keyboard::{Key, Keyboard};
use support::{click, client, message_from_bob, room, send, shell, shows};

const PARTY: &str = "!party:example.org";
const NOTICE: &str = "You are invited to join this room.";

fn invited_to_party() -> FakeClient {
    let mut party = room(PARTY, "Party");
    party.membership = Membership::Invited;
    client().with_room(party, vec![message_from_bob("m1", "welcome in")])
}

fn opened_invite() -> photon_iced::shell::Shell<photon_core::FakeCore> {
    let mut shell = shell(invited_to_party());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Party");
    shell
}

#[test]
fn opening_an_invited_room_shows_the_invite_card() {
    let shell = opened_invite();

    assert!(shows(&shell, NOTICE), "the invite notice is not shown");
    assert!(shows(&shell, "Accept"), "there is no Accept button");
    assert!(shows(&shell, "Decline"), "there is no Decline button");
}

#[test]
fn a_joined_room_shows_no_invite_card() {
    let mut shell = shell(client().with_room(room(PARTY, "Party"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Party");

    assert!(
        !shows(&shell, NOTICE),
        "a joined room shows the invite card"
    );
}

#[test]
fn accepting_joins_the_room_and_shows_its_timeline() {
    let mut shell = opened_invite();

    click(&mut shell, "Accept");

    assert!(!shows(&shell, NOTICE), "the card stays after accepting");
    assert!(
        shows(&shell, "welcome in"),
        "the joined room's timeline is not shown"
    );
}

#[test]
fn declining_closes_the_card_and_drops_the_room() {
    let mut shell = opened_invite();

    click(&mut shell, "Decline");

    assert!(!shows(&shell, NOTICE), "the card stays after declining");
    assert!(!shows(&shell, "Party"), "the declined room is still listed");
}

#[test]
fn tab_reaches_accept_and_decline_and_enter_or_space_answers() {
    let shell = opened_invite();
    let room = RoomId::new(PARTY);

    let mut keys = Keyboard::new();
    let mut answers = Vec::new();
    // The rail's People and Home, the room list's room and its two dialog buttons come first,
    // then the button that hides the room list, then the card's two.
    for _ in 0..7 {
        let _ = keys.press(shell.view(), Key::Tab);
    }
    answers.extend(keys.press(shell.view(), Key::Enter));
    let _ = keys.press(shell.view(), Key::Tab);
    answers.extend(keys.press(shell.view(), Key::Space));

    assert_eq!(
        answers,
        vec![
            Message::AnswerInvite(room.clone(), true),
            Message::AnswerInvite(room, false),
        ],
        "Tab then Enter or Space does not answer the invite"
    );
}

#[test]
fn shift_tab_walks_the_card_backwards() {
    let shell = opened_invite();
    let room = RoomId::new(PARTY);

    let mut keys = Keyboard::new();
    let mut answers = Vec::new();
    // The settings button is last, then the card's two buttons going back.
    let _ = keys.press(shell.view(), Key::ShiftTab);
    let _ = keys.press(shell.view(), Key::ShiftTab);
    answers.extend(keys.press(shell.view(), Key::Enter));
    let _ = keys.press(shell.view(), Key::ShiftTab);
    answers.extend(keys.press(shell.view(), Key::Enter));

    assert_eq!(
        answers,
        vec![
            Message::AnswerInvite(room.clone(), false),
            Message::AnswerInvite(room, true),
        ],
        "Shift+Tab does not walk Decline then Accept"
    );
}

#[test]
fn a_failed_answer_shows_why_and_keeps_the_card() {
    let client = invited_to_party();
    client.fail_next(
        elementium_client::fake::Operation::AcceptInvite,
        "the homeserver said no",
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Party");

    click(&mut shell, "Accept");

    assert!(shows(&shell, NOTICE), "the card closed on a failure");
    assert!(
        shows(&shell, "Accepting the invite failed. The log has details."),
        "the failure is not shown"
    );
}
