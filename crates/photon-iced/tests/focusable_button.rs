//! A button takes keyboard focus: Tab reaches it after the text fields, Shift+Tab goes back, and
//! Enter or Space press it (spec 016, research R19).

mod support;

use iced::Element;
use iced::Widget as _;
use iced::widget::{column, text_input};
use photon_iced::focusable_button::focusable_button;
use support::keyboard::{Key, Keyboard};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Msg {
    Typed(&'static str),
    Submitted,
    Pressed,
}

/// Two text fields, the second with an `on_submit`, then the button.
fn form<'a>() -> Element<'a, Msg> {
    column![
        text_input("first", "").on_input(|_| Msg::Typed("first")),
        text_input("second", "")
            .on_input(|_| Msg::Typed("second"))
            .on_submit(Msg::Submitted),
        focusable_button("Go", Msg::Pressed),
    ]
    .boxed()
}

fn tabs(keys: &mut Keyboard, count: usize) {
    for _ in 0..count {
        let _ = keys.press(form(), Key::Tab);
    }
}

#[test]
fn tab_reaches_the_button_after_the_text_fields() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 3);

    assert_eq!(
        keys.press(form(), Key::Enter),
        vec![Msg::Pressed],
        "the third Tab stop is not the button"
    );
}

#[test]
fn shift_tab_goes_back_to_the_text_field() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 3);
    assert_eq!(keys.press(form(), Key::Enter), vec![Msg::Pressed]);
    let _ = keys.press(form(), Key::ShiftTab);

    assert_eq!(
        keys.press(form(), Key::Enter),
        vec![Msg::Submitted],
        "Shift+Tab from the button did not land on the second field"
    );
}

#[test]
fn enter_and_space_each_press_a_focused_button() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 3);

    assert_eq!(keys.press(form(), Key::Enter), vec![Msg::Pressed]);
    assert_eq!(keys.press(form(), Key::Space), vec![Msg::Pressed]);
}

#[test]
fn an_unfocused_button_ignores_enter_and_space() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 1);

    assert!(keys.press(form(), Key::Space).is_empty());
    assert!(keys.press(form(), Key::Enter).is_empty());
}

#[test]
fn enter_in_a_focused_text_field_submits_it_and_not_the_button() {
    let mut keys = Keyboard::new();
    tabs(&mut keys, 2);

    assert_eq!(keys.press(form(), Key::Enter), vec![Msg::Submitted]);
}
