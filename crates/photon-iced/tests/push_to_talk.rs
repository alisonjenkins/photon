//! Push to talk (spec 021 C7): turned on from the microphone's menu, the key heard while held,
//! and let go when the window or the call goes away.

mod support;

use std::sync::Arc;

use iced::Event;
use iced::event::Status;
use iced::keyboard;
use iced::keyboard::Location;
use iced::keyboard::Modifiers;
use iced::keyboard::key::Code;
use iced::keyboard::key::Physical;
use photon_api::voice::TalkKey;
use photon_api::voice::VoiceApi;
use photon_api::voice::VoiceEdit;
use photon_core::FakeCore;
use photon_iced::call_bar::CallBarMsg;
use photon_iced::push_to_talk::TalkKeyMsg;
use photon_iced::push_to_talk::key;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::{click, client, room, send, settle_hides, settle_shows, shows};

const GENERAL: &str = "!general:example.org";

fn in_general() -> (Shell<FakeCore>, Arc<FakeCore>) {
    let general = photon_client::RoomSummary {
        call: vec![photon_client::CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    };
    let (mut shell, core, _port) =
        support::shell_core_port(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    settle_shows(&mut shell, "Join call");
    (shell, core)
}

fn in_a_call() -> (Shell<FakeCore>, Arc<FakeCore>) {
    let (mut shell, core) = in_general();
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    (shell, core)
}

const fn talk(held: bool) -> Message {
    Message::TalkKey(TalkKeyMsg {
        key: TalkKey::RightCtrl,
        held,
    })
}

#[test]
fn the_microphone_menu_turns_it_on_and_the_control_follows_the_key() {
    let (mut shell, core) = in_a_call();
    assert!(!shows(&shell, "Push to talk"));
    send(&mut shell, Message::CallBar(CallBarMsg::PushToTalk(true)));
    settle_shows(&mut shell, "Push to talk");
    assert!(!core.voice().snapshot().talking);

    send(&mut shell, talk(true));
    settle_shows(&mut shell, "Talking");
    assert!(core.voice().snapshot().talking);
    send(&mut shell, talk(false));
    settle_shows(&mut shell, "Push to talk");
    assert!(!core.voice().snapshot().talking);

    send(&mut shell, Message::CallBar(CallBarMsg::PushToTalk(false)));
    settle_shows(&mut shell, "Mic");
}

#[test]
fn only_the_chosen_key_talks() {
    let (mut shell, core) = in_a_call();
    send(&mut shell, Message::CallBar(CallBarMsg::PushToTalk(true)));
    assert_eq!(core.edit_voice(VoiceEdit::TalkKey(TalkKey::F9)), Ok(()));
    send(&mut shell, talk(true));
    assert!(!core.voice().snapshot().talking);
    send(
        &mut shell,
        Message::TalkKey(TalkKeyMsg {
            key: TalkKey::F9,
            held: true,
        }),
    );
    assert!(core.voice().snapshot().talking);
}

#[test]
fn losing_the_window_lets_the_key_go() {
    let (mut shell, core) = in_a_call();
    send(&mut shell, Message::CallBar(CallBarMsg::PushToTalk(true)));
    send(&mut shell, talk(true));
    assert!(core.voice().snapshot().talking);
    send(&mut shell, Message::WindowFocused(false));
    assert!(!core.voice().snapshot().talking);
}

#[test]
fn a_call_that_ends_under_a_held_key_leaves_nothing_open() {
    let (mut shell, core) = in_a_call();
    send(&mut shell, Message::CallBar(CallBarMsg::PushToTalk(true)));
    settle_shows(&mut shell, "Push to talk");
    send(&mut shell, talk(true));
    click(&mut shell, "Leave");
    settle_hides(&mut shell, "Leave");
    send(&mut shell, talk(false));
    assert!(!core.voice().snapshot().talking);
    send(&mut shell, talk(true));
    assert!(
        !core.voice().snapshot().talking,
        "the key does nothing out of a call"
    );
}

const fn pressed(code: Code, repeat: bool) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Unidentified,
        modified_key: keyboard::Key::Unidentified,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat,
    })
}

const fn released(code: Code) -> Event {
    Event::Keyboard(keyboard::Event::KeyReleased {
        key: keyboard::Key::Unidentified,
        modified_key: keyboard::Key::Unidentified,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
    })
}

/// What `event` says, told that a widget took it (`Captured`) or not.
fn heard(event: Event, status: Status) -> Option<(TalkKey, bool)> {
    match key(event, status, iced::window::Id::unique()) {
        Some(Message::TalkKey(TalkKeyMsg { key, held })) => Some((key, held)),
        _ => None,
    }
}

#[test]
fn every_talk_key_is_read_by_its_place_on_the_keyboard() {
    let codes = [
        Code::ControlRight,
        Code::AltRight,
        Code::ShiftRight,
        Code::Pause,
        Code::F8,
        Code::F9,
        Code::F10,
        Code::Backquote,
    ];
    for (code, key) in codes.into_iter().zip(TalkKey::ALL) {
        assert_eq!(
            heard(pressed(code, false), Status::Ignored),
            Some((key, true))
        );
        assert_eq!(heard(released(code), Status::Ignored), Some((key, false)));
    }
    assert_eq!(
        heard(pressed(Code::ControlLeft, false), Status::Ignored),
        None
    );
    assert_eq!(
        heard(pressed(Code::F9, true), Status::Ignored),
        None,
        "a held key is heard once"
    );
}

#[test]
fn a_text_field_keeps_only_a_key_that_types() {
    assert_eq!(
        heard(pressed(Code::ControlRight, false), Status::Captured),
        Some((TalkKey::RightCtrl, true))
    );
    assert_eq!(
        heard(pressed(Code::Backquote, false), Status::Captured),
        None
    );
    assert_eq!(
        heard(released(Code::Backquote), Status::Captured),
        Some((TalkKey::Backquote, false)),
        "a release always counts"
    );
}
