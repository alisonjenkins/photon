//! Translating a message from its menu in the iced window, over the real core.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_core::FakeCore;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::TimelineMsg;
use photon_iced::translations::HIDE_TRANSLATION;
use photon_iced::translations::PICK_LANGUAGE;
use photon_iced::translations::TRANSLATE;
use photon_platform::fake::FakeTranslator;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// The room open on one message, with the menu of the message open.
fn with_open_menu(said: &str, translator: Option<FakeTranslator>) -> Shell<FakeCore> {
    let message = message_from_bob("m1", said);
    let mut shell = shell(client().with_room(room(GENERAL, "General"), vec![message]));
    if let Some(translator) = translator {
        shell.core().use_translator(Arc::new(translator));
    }
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    open_menu(&mut shell);
    shell
}

fn open_menu(shell: &mut Shell<FakeCore>) {
    let menu = TimelineMsg::ToggleMenu(Arc::from("m1"));
    send(shell, Message::Timeline(menu));
}

#[test]
fn the_menu_puts_the_translation_under_the_message_and_takes_it_away() {
    let mut shell = with_open_menu("Hallo du", Some(FakeTranslator::default()));
    click(&mut shell, TRANSLATE);
    assert!(shows(&shell, "(de-en) Hallo du"));
    assert!(shows(&shell, "Hallo du"), "the message itself stays");
    assert!(shows(&shell, "German ▾") && shows(&shell, "English ▾"));
    open_menu(&mut shell);
    click(&mut shell, HIDE_TRANSLATION);
    assert!(!shows(&shell, "(de-en) Hallo du"));
}

#[test]
fn another_language_is_picked_from_the_list_on_either_side() {
    let mut shell = with_open_menu("Na", Some(FakeTranslator::default()));
    click(&mut shell, TRANSLATE);
    click(&mut shell, &format!("{PICK_LANGUAGE} ▾"));
    click(&mut shell, "German");
    assert!(shows(&shell, "(de-en) Na"));
    assert!(!shows(&shell, "French"), "the list closed");
    click(&mut shell, "English ▾");
    click(&mut shell, "French");
    assert!(shows(&shell, "(de-fr) Na"));
}

#[test]
fn a_language_is_fetched_after_a_press() {
    let mut shell = with_open_menu("Hallo du", Some(FakeTranslator::without_model(2_000_000)));
    shell.core().port().serve_file(vec![0; 2_000_000]);
    click(&mut shell, TRANSLATE);
    click(&mut shell, "Fetch 2 MB");
    assert!(shows(&shell, "(de-en) Hallo du"));
}

#[test]
fn without_a_translator_it_is_not_offered() {
    let shell = with_open_menu("Hallo du", None);
    assert!(!shows(&shell, TRANSLATE));
}
