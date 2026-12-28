//! A button takes keyboard focus: Tab reaches it after the text fields, Shift+Tab goes back, and
//! Enter or Space press it (spec 016, research R19).
#![allow(clippy::expect_used)]

mod support;

use iced::Widget as _;
use iced::widget::{column, text_input, tooltip};
use iced::{Element, Event, Point, Theme, mouse};
use iced_test::simulator;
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

fn go() -> Element<'static, Msg> {
    focusable_button("Go", Msg::Pressed).boxed()
}

/// A picture of `sim`, compared with the one saved at `path` (saved there if none is yet).
fn matches_saved(sim: &mut iced_test::Simulator<'_, Msg>, path: &std::path::Path) -> bool {
    sim.snapshot(&Theme::Light)
        .expect("a picture of the button")
        .matches_image(path)
        .expect("the pictures compare")
}

#[test]
fn a_button_is_ringed_once_the_keyboard_uses_it() {
    let path = std::env::temp_dir().join(format!("photon-ring-{}.png", std::process::id()));
    let _ = std::fs::remove_file(&path);

    // The pointer rests on the button both times, so only focus differs.
    let mut hovered = simulator(go());
    let centre = hovered
        .find("Go")
        .expect("the button's label")
        .visible_bounds()
        .expect("the label is on screen")
        .center();
    hovered.point_at(centre);
    assert!(matches_saved(&mut hovered, &path), "the picture is saved");

    let mut focused = simulator(go());
    let _ = focused.click("Go").expect("the button can be clicked");
    let pressed = matches_saved(&mut focused, &path);
    let _ = focused.tap_key(iced::keyboard::key::Named::Enter);
    let used = matches_saved(&mut focused, &path);
    let _ = std::fs::remove_file(&path);

    assert!(pressed, "a press of the mouse needs no ring");
    assert!(!used, "the button that Enter pressed looks like any other");
}

#[test]
fn the_pointer_over_a_button_is_a_hand() {
    let mut keys = Keyboard::new();

    assert_eq!(
        keys.cursor_over(go(), Point::new(5.0, 5.0)),
        mouse::Interaction::Pointer,
        "the button does not ask for the hand cursor"
    );
}

#[test]
fn a_tooltip_inside_the_button_still_opens() {
    let tip = tooltip("Go", "What Go does");
    let mut sim = simulator(focusable_button(tip, Msg::Pressed).boxed());
    let centre = sim
        .find("Go")
        .expect("the button's label")
        .visible_bounds()
        .expect("the label is on screen")
        .center();
    sim.point_at(centre);
    let _ = sim.simulate([Event::Mouse(mouse::Event::CursorMoved { position: centre })]);

    assert!(
        sim.find("What Go does").is_ok(),
        "the tooltip's overlay does not get through the focus ring"
    );
}
