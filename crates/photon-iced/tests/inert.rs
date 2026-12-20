//! The window behind an open card: drawn as it is, but no click, key, Tab or search reaches it.
#![allow(clippy::expect_used)]

mod support;

use iced::Widget as _;
use iced::widget::{column, text};
use iced::{Element, Theme};
use iced_test::simulator;
use photon_iced::focusable_button::focusable_button;
use photon_iced::inert::inert;
use support::keyboard::{Key, Keyboard};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Msg {
    Pressed(u8),
}

fn buttons(count: u8) -> Element<'static, Msg> {
    let mut list = column![text("Behind the card")].spacing(4);
    for n in 0..count {
        list = list.push(focusable_button(text(format!("Button {n}")), Msg::Pressed(n)).boxed());
    }
    list.boxed()
}

/// Whether `view` draws the same picture as `plain`: the picture is saved once, then compared.
fn draws_like(plain: Element<'_, Msg>, view: Element<'_, Msg>, name: &str) -> bool {
    let path = std::env::temp_dir().join(format!("photon-inert-{name}-{}.png", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let wanted = simulator(plain)
        .snapshot(&Theme::Light)
        .expect("a picture of the plain view");
    assert!(wanted.matches_image(&path).expect("the picture is saved"));
    let got = simulator(view)
        .snapshot(&Theme::Light)
        .expect("a picture of the inert view");
    let same = got.matches_image(&path).expect("the pictures compare");
    let _ = std::fs::remove_file(&path);
    same
}

#[test]
fn it_draws_what_it_wraps() {
    assert!(
        draws_like(buttons(2), inert(buttons(2)), "same"),
        "the inert view does not look like what it wraps"
    );
}

#[test]
fn it_keeps_drawing_what_it_wraps_as_that_grows() {
    // A view that grows between frames, as the room list does, reuses the widget state.
    let mut keys = Keyboard::new();
    let _ = keys.press(inert(buttons(1)), Key::Tab);
    let _ = keys.press(inert(buttons(3)), Key::Tab);

    assert!(
        draws_like(buttons(3), inert(buttons(3)), "grown"),
        "the grown view is not drawn whole"
    );
}

#[test]
fn the_sweep_below_does_click_the_plain_button() {
    let mut ui = simulator(buttons(1));
    for y in (0..120).step_by(4) {
        ui.point_at(iced::Point::new(
            12.0,
            f32::from(u8::try_from(y).expect("small")),
        ));
        let _ = ui.simulate(simulator::click());
    }
    assert!(
        ui.into_messages().count() > 0,
        "the sweep misses the button"
    );
}

#[test]
fn a_click_on_it_does_nothing() {
    let mut ui = simulator(inert(buttons(1)));
    // Somewhere in this sweep down the left edge is the button.
    for y in (0..120).step_by(4) {
        ui.point_at(iced::Point::new(
            12.0,
            f32::from(u8::try_from(y).expect("small")),
        ));
        let _ = ui.simulate(simulator::click());
    }

    assert_eq!(ui.into_messages().count(), 0, "a click reached the content");
}

#[test]
fn tab_never_lands_in_it_and_enter_presses_nothing() {
    let mut keys = Keyboard::new();
    let view = || inert(buttons(2));
    let _ = keys.press(view(), Key::Tab);
    let _ = keys.press(view(), Key::Tab);

    assert!(
        keys.press(view(), Key::Enter).is_empty(),
        "Tab focused a button inside the inert view"
    );
}

#[test]
fn search_finds_nothing_inside() {
    assert!(simulator(buttons(1)).find("Button 0").is_ok());
    assert!(
        simulator(inert(buttons(1))).find("Button 0").is_err(),
        "the inert view's text can be found"
    );
}

/// A text field that sends `Pressed(9)` on Enter. It takes input (iced master leaves a field
/// without `on_input` disabled, and a disabled field never submits).
fn field() -> Element<'static, Msg> {
    column![
        iced::widget::text_input("", "")
            .on_input(|_| Msg::Pressed(0))
            .on_submit(Msg::Pressed(9))
    ]
    .boxed()
}

#[test]
fn a_field_focused_before_it_went_inert_takes_no_keys() {
    let mut keys = Keyboard::new();
    let _ = keys.press(field(), Key::Tab);
    assert_eq!(
        keys.press(field(), Key::Enter),
        vec![Msg::Pressed(9)],
        "the plain field did not take focus"
    );

    assert!(
        keys.press(inert(field()), Key::Enter).is_empty(),
        "a key reached the field behind the card"
    );
}
