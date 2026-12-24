//! Being called (spec 021 T010): a card over the window names the caller and offers Join and
//! Decline, by mouse and by keyboard, and leaves what the user was doing alone.

mod support;

use std::time::Duration;

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::ringing::CallKind;
use photon_client::{CallAlert, CallIntent, CallMember, CallNotification, RoomKind, RoomSummary};
use photon_core::{FakeCallCommand, FakeCore, FakePort};
use photon_iced::shell::{Message, Shell};
use photon_client::ItemBody;
use photon_client::ItemContent;
use support::keyboard::{Key, Keyboard};
use support::{
    USER, click, client, message_from_bob, room, send, settle_shows, settle_until,
    shell_with_port, shows, sign_in,
};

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
    bob_calls_with(shell, port, CallIntent::Video);
}

fn bob_calls_with(shell: &mut Shell<FakeCore>, port: &FakePort, intent: CallIntent) {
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
        by_name: false,
        intent,
        rings_for: Duration::from_mins(10),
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
fn a_voice_call_is_answered_with_the_camera_off() {
    let (mut shell, port) = signed_in();
    bob_calls_with(&mut shell, &port, CallIntent::Audio);
    assert!(shows(&shell, "Incoming voice call"));
    click(&mut shell, "Join");
    settle_until(&mut shell, "the call is joined", |_| {
        joins(&port) == [join(DM)]
    });
    let start = shell.core().calls().call_start();
    assert_eq!((start.kind, start.camera_on), (CallKind::Voice, false));
}

#[test]
fn join_during_another_call_leaves_that_one_first() {
    let (mut shell, port) = signed_in();
    click(&mut shell, "Team");
    click(&mut shell, "Video call");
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
    assert_eq!(join, [Message::AnswerCall(RoomId::new(DM), CallKind::Video)]);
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

/// Signed in, with a voice call from Bob in [`DM`] that this account declined.
fn after_a_declined_call() -> (Shell<FakeCore>, FakePort) {
    let mut chat = room(DM, "Bob Smith");
    chat.kind = photon_client::RoomKind::Direct;
    let mut declined = message_from_bob("1", "");
    if let ItemBody::Event(event) = &mut declined.body {
        event.content = ItemContent::CallNotice {
            intent: CallIntent::Audio,
            live: false,
            declined: true,
            declined_by_me: true,
        };
    }
    let client = client()
        .with_room(chat, vec![declined])
        .with_room(room(TEAM, "Team"), Vec::new());
    let (mut shell, port) = shell_with_port(client);
    sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

/// Photon closed during a call in [`DM`] that Bob is still in, and starts again.
fn cut_off() -> (Shell<FakeCore>, FakePort) {
    let mut dm = room(DM, "Bob Smith");
    dm.call = vec![CallMember {
        user_id: "@bob:example.org".to_owned(),
        display_name: Some("Bobby".to_owned()),
        avatar: None,
    }];
    let (mut shell, port) = shell_with_port(client().with_room(dm, Vec::new()));
    shell
        .core()
        .cut_off_from(&UserId::new(USER), &RoomId::new(DM), CallKind::Voice);
    sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

#[test]
fn a_call_nobody_took_is_called_back_from_its_line_as_what_it_was() {
    let (mut shell, port) = after_a_declined_call();
    send(&mut shell, Message::OpenRoom(RoomId::new(DM)));
    settle_shows(&mut shell, "Call back");
    click(&mut shell, "Call back");
    settle_until(&mut shell, "the call is joined", |_| {
        joins(&port) == [join(DM)]
    });
    assert_eq!(shell.core().calls().call_start().kind, CallKind::Voice);
}

#[test]
fn calling_back_during_another_call_leaves_that_one_first() {
    let (mut shell, port) = after_a_declined_call();
    click(&mut shell, "Team");
    click(&mut shell, "Video call");
    settle_until(&mut shell, "the first call is joined", |_| {
        joins(&port) == [join(TEAM)]
    });
    send(&mut shell, Message::OpenRoom(RoomId::new(DM)));
    send(&mut shell, Message::CallBack(CallKind::Voice));
    settle_until(&mut shell, "the second call is joined", |_| {
        joins(&port) == [join(TEAM), FakeCallCommand::Leave, join(DM)]
    });
}

const STILL_IN: &str = "1 person is still in the call you were in.";

#[test]
fn a_call_photon_closed_in_is_offered_again_and_rejoined() {
    let (mut shell, port) = cut_off();
    assert!(shows(&shell, STILL_IN));
    assert!(joins(&port).is_empty(), "it joined without being asked");
    click(&mut shell, "Rejoin");
    assert!(!shows(&shell, STILL_IN));
    assert_eq!(shell.gui().open_room_id(), Some(&RoomId::new(DM)));
    settle_until(&mut shell, "the call is joined", |_| {
        joins(&port) == [join(DM)]
    });
    assert!(!shell.core().calls().call_start().camera_on);
}

#[test]
fn not_now_takes_the_offer_away() {
    let (mut shell, port) = cut_off();
    click(&mut shell, "Not now");
    assert!(!shows(&shell, STILL_IN));
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, STILL_IN));
    assert!(joins(&port).is_empty());
}

#[test]
fn a_call_to_someone_says_that_it_rings_and_that_they_declined() {
    let direct = RoomSummary {
        kind: RoomKind::Direct,
        ..room(DM, "Bob Smith")
    };
    let (mut shell, port) = shell_with_port(client().with_room(direct, Vec::new()));
    sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "@");
    click(&mut shell, "Bob Smith");
    click(&mut shell, "Video call");
    settle_until(&mut shell, "it says that it rings", |shell| {
        shows(shell, "Ringing Bob Smith\u{2026}")
    });
    assert!(!shows(&shell, "In the call."));
    port.deliver_call_alert(CallAlert::Declined {
        room_id: DM.to_owned(),
        notification_id: "$ring".to_owned(),
        user_id: "@bob:example.org".to_owned(),
    });
    drop(shell.update(Message::CoreChanged));
    assert!(shows(&shell, "Bob Smith declined the call."));
}
