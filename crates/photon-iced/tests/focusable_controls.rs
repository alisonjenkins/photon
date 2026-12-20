//! A checkbox, a toggler and a radio take keyboard focus like a button: Tab reaches each one,
//! and Enter or Space toggles or selects it (spec 016, research R19, T069).

mod support;

use iced::Element;
use iced::Widget as _;
use iced::widget::{column, text_input};
use photon_iced::focusable_controls::{focusable_checkbox, focusable_radio, focusable_toggler};
use support::keyboard::{Key, Keyboard};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Msg {
    Typed,
    Checked(bool),
    Switched(bool),
    Picked(u8),
}

/// A text field, then a checkbox that is off, a toggler that is on, and two radio options
/// with the first selected.
fn form<'a>() -> Element<'a, Msg> {
    column![
        text_input("name", "").on_input(|_| Msg::Typed),
        focusable_checkbox("Remember me", false, Msg::Checked),
        focusable_toggler("Sounds", true, Msg::Switched),
        focusable_radio("Small", 0, Some(0), Msg::Picked),
        focusable_radio("Large", 1, Some(0), Msg::Picked),
    ]
    .boxed()
}

fn tabs(keys: &mut Keyboard, count: usize) {
    for _ in 0..count {
        let _ = keys.press(form(), Key::Tab);
    }
}

#[test]
fn tab_reaches_the_checkbox_after_the_text_field_and_enter_checks_it() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 2);

    assert_eq!(
        keys.press(form(), Key::Enter),
        vec![Msg::Checked(true)],
        "the second Tab stop is not the checkbox"
    );
}

#[test]
fn space_checks_a_focused_checkbox() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 2);

    assert_eq!(keys.press(form(), Key::Space), vec![Msg::Checked(true)]);
}

#[test]
fn enter_and_space_switch_a_focused_toggler_off() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 3);

    assert_eq!(keys.press(form(), Key::Enter), vec![Msg::Switched(false)]);
    assert_eq!(keys.press(form(), Key::Space), vec![Msg::Switched(false)]);
}

#[test]
fn each_radio_option_is_its_own_tab_stop_and_enter_or_space_selects_it() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 4);
    assert_eq!(keys.press(form(), Key::Enter), vec![Msg::Picked(0)]);

    let _ = keys.press(form(), Key::Tab);
    assert_eq!(
        keys.press(form(), Key::Space),
        vec![Msg::Picked(1)],
        "the Tab after the first option did not reach the second"
    );
}

#[test]
fn shift_tab_goes_back_from_the_toggler_to_the_checkbox() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 3);
    let _ = keys.press(form(), Key::ShiftTab);

    assert_eq!(keys.press(form(), Key::Enter), vec![Msg::Checked(true)]);
}

#[test]
fn unfocused_controls_ignore_enter_and_space() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 1);

    assert!(keys.press(form(), Key::Space).is_empty());
    assert!(keys.press(form(), Key::Enter).is_empty());
}
