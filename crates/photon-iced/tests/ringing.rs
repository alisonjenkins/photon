//! Being called (spec 021 T010): a card over the window names the caller and offers Join and
//! Decline, by mouse and by keyboard, and leaves what the user was doing alone.

mod support;

use std::time::Duration;

use photon_api::RoomId;
use photon_client::{CallAlert, CallIntent, CallMember, CallNotification};
use photon_core::{FakeCallCommand, FakeCore, FakePort};
use photon_iced::shell::{Message, Shell};
use support::keyboard::{Key, Keyboard};
use support::{click, client, room, send, settle_until, shell_with_port, shows, sign_in};

const DM: &str = "!dm:example.org";
const TEAM: &str = "!team:example.org";
const CALLING: &str = "Incoming video call";

fn signed_in() -> (Shell<FakeCore>, FakePort) {
    let client = client()
        .with_room(room(DM, "Bob Smith"), Vec::new())
        .with_room(room(TEAM, "Team"), Vec::new());
    let (mut shell, port) = shell_with_port(client);
    sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

/// Bob starts to call in [`DM`]. The ringing itself, which lasts as long as the call does, is
/// not run: only what the window shows is tested here.
fn bob_calls(shell: &mut Shell<FakeCore>, port: &FakePort) {
    port.deliver_call_alert(CallAlert::Started(CallNotification {
        room_id: DM.to_owned(),
        room_name: "Bob Smith".to_owned(),
        notification_id: "$ring".to_owned(),
        caller: CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bobby".to_owned()),
            avatar: None,
        },
        ring: true,
        direct: true,
        intent: CallIntent::Video,
        rings_for: Duration::from_secs(600),
    }));
    drop(shell.update(Message::CoreChanged));
}

fn joins(port: &FakePort) -> Vec<FakeCallCommand> {
    port.call_commands()
        .into_iter()
        .filter(|command| {
            matches!(
                command,
                FakeCallCommand::Join { .. } | FakeCallCommand::Leave
            )
        })
        .collect()
}

fn join(room: &str) -> FakeCallCommand {
    FakeCallCommand::Join {
        room_id: room.to_owned(),
    }
}

#[test]
fn an_incoming_call_names_the_caller_and_offers_both_answers() {
    let (mut shell, port) = signed_in();
    assert!(!shows(&shell, CALLING));
    bob_calls(&mut shell, &port);
    for text in ["Bobby", CALLING, "Join", "Decline"] {
        assert!(shows(&shell, text), "the card does not show {text:?}");
    }
}

#[test]
fn join_opens_the_room_and_joins_its_call() {
    let (mut shell, port) = signed_in();
    bob_calls(&mut shell, &port);
    click(&mut shell, "Join");
    assert!(!shows(&shell, CALLING), "it still rings after joining");
    assert_eq!(shell.gui().open_room_id(), Some(&RoomId::new(DM)));
    settle_until(&mut shell, "the call is joined", |_| {
        joins(&port) == [join(DM)]
    });
}

#[test]
fn join_during_another_call_leaves_that_one_first() {
    let (mut shell, port) = signed_in();
    click(&mut shell, "Team");
    click(&mut shell, "Join call");
    settle_until(&mut shell, "the first call is joined", |_| {
        joins(&port) == [join(TEAM)]
    });
    bob_calls(&mut shell, &port);
    click(&mut shell, "Join");
    settle_until(&mut shell, "the second call is joined", |_| {
        joins(&port) == [join(TEAM), FakeCallCommand::Leave, join(DM)]
    });
    assert!(!shows(&shell, CALLING), "it still rings after joining");
}

#[test]
fn decline_closes_the_card_and_tells_the_caller() {
    let (mut shell, port) = signed_in();
    bob_calls(&mut shell, &port);
    click(&mut shell, "Decline");
    assert!(!shows(&shell, CALLING), "it still rings after declining");
    assert_eq!(port.declined_calls(), [(DM.to_owned(), "$ring".to_owned())]);
    assert!(joins(&port).is_empty());
}

#[test]
fn the_keyboard_reaches_both_answers() {
    let (mut shell, port) = signed_in();
    bob_calls(&mut shell, &port);
    let mut keys = Keyboard::new();
    // The card is over everything, so it is last in the Tab order: going back finds it first.
    let _ = keys.press(shell.view(), Key::ShiftTab);
    let decline = keys.press(shell.view(), Key::Enter);
    let _ = keys.press(shell.view(), Key::ShiftTab);
    let join = keys.press(shell.view(), Key::Space);
    assert_eq!(decline, [Message::DeclineCall(RoomId::new(DM))]);
    assert_eq!(join, [Message::AnswerCall(RoomId::new(DM))]);
}

#[test]
fn a_call_that_starts_to_ring_does_not_take_the_focus() {
    let (mut shell, port) = signed_in();
    let mut keys = Keyboard::new();
    for _ in 0..4 {
        let _ = keys.press(shell.view(), Key::Tab);
    }
    let before = keys.press(shell.view(), Key::Enter);
    assert!(!before.is_empty(), "nothing had the focus to begin with");
    bob_calls(&mut shell, &port);
    let after = keys.press(shell.view(), Key::Enter);
    assert_eq!(after, before, "the focus moved when the call came in");
}
