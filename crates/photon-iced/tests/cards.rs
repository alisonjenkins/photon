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
