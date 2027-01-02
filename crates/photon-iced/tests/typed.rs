//! Typing or pasting with no text field focused goes to the composer, when it is on screen.
#![allow(clippy::expect_used)]

mod support;

use iced::Event;
use iced::clipboard;
use iced::event::Status;
use iced::keyboard;
use iced::keyboard::Key;
use iced::keyboard::Location;
use iced::keyboard::Modifiers;
use iced::keyboard::key::Code;
use iced::keyboard::key::Named;
use iced::keyboard::key::Physical;
use iced::window;
use photon_api::drafts::DraftsApi;
use photon_api::voice::TalkKey;
use photon_api::voice::VoiceApi;
use photon_api::voice::VoiceEdit;
use photon_core::FakeCore;
use photon_iced::attach::MAX_ATTACH_BYTES;
use photon_iced::composer::CLIPBOARD_UNREADABLE;
use photon_iced::composer::ComposerMsg;
use photon_iced::composer::NOTHING_TO_PASTE;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::typed;
use photon_iced::typed::TypedMsg;
use support::client;
use support::room;
use support::send;
use support::shell;

const GENERAL: &str = "!general:example.org";

fn press(key: Key, code: Code, modifiers: Modifiers, text: Option<&str>) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    })
}

fn letter(text: &str) -> Event {
    press(
        Key::Character(text.into()),
        Code::KeyA,
        Modifiers::empty(),
        Some(text),
    )
}

/// A signed-in shell with General open.
fn general() -> Shell<FakeCore> {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    support::click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

fn draft(shell: &Shell<FakeCore>) -> String {
    let id = shell.core().composer_draft_id(GENERAL, None);
    shell.core().draft(&id).text.to_string()
}

fn type_unfocused(shell: &mut Shell<FakeCore>, event: Event) {
    if let Some(message) = typed::key(event, Status::Ignored, window::Id::unique()) {
        send(shell, message);
    }
}

#[test]
fn letters_typed_with_nothing_focused_are_written_in_the_message() {
    let mut shell = general();
    for text in ["h", "é", "!"] {
        type_unfocused(&mut shell, letter(text));
    }
    assert_eq!(draft(&shell), "hé!");
}

#[test]
fn a_key_a_field_took_is_not_typed_again() {
    assert_eq!(
        typed::key(letter("h"), Status::Captured, window::Id::unique()),
        None
    );
}

#[test]
fn keys_that_write_nothing_are_left_alone() {
    let named = |key, code, text| press(Key::Named(key), code, Modifiers::empty(), text);
    let events = [
        named(Named::Enter, Code::Enter, Some("\r")),
        named(Named::Space, Code::Space, Some(" ")),
        named(Named::Backspace, Code::Backspace, Some("\u{8}")),
        named(Named::ArrowUp, Code::ArrowUp, None),
        press(
            Key::Character("k".into()),
            Code::KeyK,
            Modifiers::CTRL,
            Some("k"),
        ),
        press(
            Key::Character("k".into()),
            Code::KeyK,
            Modifiers::ALT,
            Some("k"),
        ),
    ];
    for event in events {
        assert_eq!(
            typed::key(event.clone(), Status::Ignored, window::Id::unique()),
            None,
            "{event:?}"
        );
    }
}

#[test]
fn ctrl_v_with_nothing_focused_pastes() {
    let window = window::Id::unique();
    let key = |modifiers| {
        typed::key(
            press(Key::Character("v".into()), Code::KeyV, modifiers, Some("v")),
            Status::Ignored,
            window,
        )
    };
    assert_eq!(
        key(Modifiers::COMMAND),
        Some(Message::Typed(TypedMsg::Paste(window)))
    );
    assert_eq!(key(Modifiers::COMMAND | Modifiers::SHIFT), None);
}

#[test]
fn typing_behind_a_card_writes_nothing() {
    let mut shell = general();
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    type_unfocused(&mut shell, letter("h"));
    assert_eq!(draft(&shell), "");
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    type_unfocused(&mut shell, letter("h"));
    assert_eq!(draft(&shell), "h");
}

#[test]
fn typing_with_no_room_open_writes_nothing() {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    type_unfocused(&mut shell, letter("h"));
    assert_eq!(draft(&shell), "");
}

/// The key above Tab writes its character like any other, unless it is held to talk in a call.
#[test]
fn the_talk_key_types_only_out_of_a_call() {
    let general = photon_client::RoomSummary {
        call: vec![photon_client::CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    };
    let mut shell = shell(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    support::click(&mut shell, "General");
    support::settle_shows(&mut shell, "Join call");
    for edit in [
        VoiceEdit::TalkKey(TalkKey::Backquote),
        VoiceEdit::PushToTalk(true),
    ] {
        shell.core().edit_voice(edit).expect("the edit is taken");
    }
    let key = || {
        press(
            Key::Character("`".into()),
            Code::Backquote,
            Modifiers::empty(),
            Some("`"),
        )
    };
    type_unfocused(&mut shell, key());
    assert_eq!(draft(&shell), "`");

    support::click(&mut shell, "Join call");
    support::settle_shows(&mut shell, "In the call.");
    type_unfocused(&mut shell, key());
    assert_eq!(draft(&shell), "`");
    type_unfocused(&mut shell, letter("h"));
    assert_eq!(draft(&shell), "`h");
}

#[test]
fn what_is_typed_stays_out_of_logs() {
    let message = typed::key(letter("h"), Status::Ignored, window::Id::unique());
    assert_eq!(format!("{message:?}"), "Some(Typed(Text))");
}

fn no_text(shell: &mut Shell<FakeCore>, why: clipboard::Error) {
    send(shell, Message::Composer(ComposerMsg::PastedNoText(why)));
}

fn picture(shell: &mut Shell<FakeCore>) {
    let picture = photon_native::clipboard::from_rgba(1, 1, vec![9, 9, 9, 255], MAX_ATTACH_BYTES);
    let pasted = Ok(Some(picture.expect("a PNG")));
    send(shell, Message::Composer(ComposerMsg::Pasted(pasted)));
}

#[test]
fn pasting_from_an_empty_clipboard_says_so() {
    let mut shell = general();
    no_text(&mut shell, clipboard::Error::ContentNotAvailable);
    assert!(support::shows(&shell, NOTHING_TO_PASTE));
}

#[test]
fn a_clipboard_the_system_keeps_back_is_not_called_empty() {
    let mut shell = general();
    no_text(&mut shell, clipboard::Error::ClipboardUnavailable);
    assert!(support::shows(&shell, CLIPBOARD_UNREADABLE));
}

#[test]
fn a_picture_on_the_clipboard_is_something_to_paste() {
    let mut text_first = general();
    no_text(&mut text_first, clipboard::Error::ContentNotAvailable);
    picture(&mut text_first);
    assert!(!support::shows(&text_first, NOTHING_TO_PASTE));

    let mut picture_first = general();
    picture(&mut picture_first);
    no_text(&mut picture_first, clipboard::Error::ContentNotAvailable);
    assert!(!support::shows(&picture_first, NOTHING_TO_PASTE));
}
