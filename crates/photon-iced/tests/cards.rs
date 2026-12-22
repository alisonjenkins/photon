//! The cards layer: a modal card over a dim layer that Escape or a click outside closes.
#![allow(clippy::expect_used)]

mod support;

use iced::keyboard::{Event, Key, Modifiers, key::Named};
use photon_iced::cards::{self, CardsMsg};
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;
use support::{send, shell, shows};

const fn escape() -> Event {
    Event::KeyPressed {
        key: Key::Named(Named::Escape),
        modified_key: Key::Named(Named::Escape),
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Escape),
        location: iced::keyboard::Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    }
}

#[test]
fn escape_asks_to_dismiss_the_top_card() {
    assert_eq!(
        cards::escape_key(escape()),
        Some(Message::Cards(CardsMsg::Dismiss))
    );
}

#[test]
fn other_keys_ask_for_nothing() {
    let tab = Event::KeyReleased {
        key: Key::Named(Named::Tab),
        modified_key: Key::Named(Named::Tab),
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Tab),
        location: iced::keyboard::Location::Standard,
        modifiers: Modifiers::empty(),
    };
    assert_eq!(cards::escape_key(tab), None);
}

#[test]
fn dismissing_closes_the_open_settings_card() {
    let mut shell = shell(support::client());
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    assert!(shows(&shell, "Close settings"), "the card did not open");

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));

    assert!(!shows(&shell, "Close settings"), "the card stayed open");
    assert!(shows(&shell, "Settings"), "the opener is gone");
}

#[test]
fn dismissing_with_no_card_open_does_nothing() {
    let mut shell = shell(support::client());
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(shows(&shell, "Settings"));
}

#[test]
fn the_settings_button_shares_the_room_list_buttons_row_so_it_takes_no_height() {
    // Signed in, nothing sits over the panels: the Settings button heads the chat beside
    // the room list's button, in a row that is there anyway.
    let mut shell = shell(support::client());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    let mut ui = iced_test::simulator(shell.view());
    let button = ui.find("Settings").map(|found| found.bounds()).ok();
    let toggle = ui
        .find("Hide rooms")
        .or_else(|_| ui.find("Show rooms"))
        .map(|found| found.bounds())
        .ok();
    assert!(
        button.zip(toggle).is_some_and(|(button, toggle)| {
            let middle = button.center_y();
            toggle.y <= middle && middle <= toggle.y + toggle.height
        }),
        "the Settings button is not on the room list button's row: {button:?} vs {toggle:?}"
    );
}
