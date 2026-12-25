//! The invite card (spec 017, T033, row 17): opening a room the account is invited to shows
//! the invite with Accept and Decline, which Tab reaches and Enter or Space presses.

mod support;

use photon_client::Membership;
use photon_client::fake::FakeClient;
use photon_api::RoomId;
use photon_api::UserId;
use photon_iced::ignore::IgnoreMsg;
use photon_iced::room_list::INVITE;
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
fn the_list_marks_an_invite_until_it_is_accepted() {
    let mut shell = shell(invited_to_party());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, INVITE), "the invite looks like any other room");

    click(&mut shell, "Party");
    click(&mut shell, "Accept");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, INVITE), "a joined room is marked as an invite");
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
    // The top line, the rail and the room list come first, then the card's two buttons.
    for _ in 0..24 {
        let _ = keys.press(shell.view(), Key::Tab);
        let pressed = keys.press(shell.view(), Key::Enter);
        if matches!(pressed[..], [Message::AnswerInvite(..)]) {
            answers.extend(pressed);
            break;
        }
    }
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
    // The card's two buttons are last, so going back reaches them first.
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
        photon_client::fake::Operation::AcceptInvite,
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

#[test]
fn the_card_says_who_sent_the_invite_and_that_they_may_be_a_stranger() {
    let client = invited_to_party().with_inviter(PARTY, "@mal:example.org", Some("Bob"));
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Party");

    assert!(shows(&shell, "From Bob (@mal:example.org)"));
    assert!(shows(
        &shell,
        "No rooms you share with them were found. They may be a stranger."
    ));
}

#[test]
fn the_card_shows_what_was_written_with_the_invite() {
    let client = invited_to_party()
        .with_inviter(PARTY, "@bob:example.org", None)
        .with_invite_message(PARTY, "Bring cake");
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Party");
    assert!(shows(&shell, "They wrote: Bring cake"));
}

#[test]
fn a_strangers_invites_are_all_declined_and_the_stranger_ignored_from_the_keyboard() {
    const OTHER: &str = "!other:example.org";
    const MAL: &str = "@mal:example.org";
    let mut other = room(OTHER, "Prizes");
    other.membership = Membership::Invited;
    let client = invited_to_party()
        .with_room(other, Vec::new())
        .with_inviter(PARTY, MAL, None)
        .with_inviter(OTHER, MAL, None);
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Party");

    // The card's last button.
    let mut keys = Keyboard::new();
    let _ = keys.press(shell.view(), Key::ShiftTab);
    let pressed = keys.press(shell.view(), Key::Enter);
    let refuse = IgnoreMsg::Refuse(UserId::new(MAL));
    assert_eq!(pressed, vec![Message::Ignore(refuse.clone())]);
    send(&mut shell, Message::Ignore(refuse));

    assert!(!shows(&shell, NOTICE), "the card stays");
    assert!(!shows(&shell, "Party") && !shows(&shell, "Prizes"));
    assert!(client.invites_from(MAL).is_empty());
}
