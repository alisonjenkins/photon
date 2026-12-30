//! A finger held still on something opens what a right click opens there.

#![allow(clippy::expect_used)]

use iced::time::{Duration, Instant};
use iced::touch::{Event as Touch, Finger};
use iced::widget::{mouse_area, text};
use iced::{Event, Point, Widget as _, window};
use iced_test::{Simulator, simulator};
use photon_iced::focusable_button::focusable_button;
use photon_iced::long_press::{HOLD, STRAY, long_press};

#[derive(Debug, Clone, PartialEq)]
enum Said {
    Pressed,
    Menu,
}

const FINGER: Finger = Finger(1);
/// Far longer than the hold, as the times here are made before a first drawing that can take
/// seconds on a slow machine.
const LONG: Duration = HOLD.saturating_mul(120);
const AT: Point = Point::new(5.0, 5.0);

fn row<'a>() -> Simulator<'a, Said> {
    let row =
        mouse_area(focusable_button(text("A room"), Said::Pressed)).on_right_press(Said::Menu);
    let mut ui = simulator(long_press(row.boxed()));
    ui.point_at(AT);
    ui
}

const fn down(at: Point) -> Event {
    Event::Touch(Touch::FingerPressed {
        id: FINGER,
        position: at,
    })
}

const fn moved(at: Point) -> Event {
    Event::Touch(Touch::FingerMoved {
        id: FINGER,
        position: at,
    })
}

const fn up() -> Event {
    Event::Touch(Touch::FingerLifted {
        id: FINGER,
        position: AT,
    })
}

fn drawn_after(wait: Duration) -> Event {
    let then = Instant::now().checked_add(wait).expect("a time not far on");
    Event::Window(window::Event::RedrawRequested(then))
}

fn said(events: &[Event]) -> Vec<Said> {
    let mut ui = row();
    for event in events {
        let _ = ui.simulate([event.clone()]);
    }
    ui.into_messages().collect()
}

#[test]
fn a_finger_held_still_opens_the_menu_and_presses_nothing() {
    let held = said(&[down(AT), drawn_after(LONG), drawn_after(LONG), up()]);
    assert_eq!(held, [Said::Menu], "once, and lifting it is no press");
}

#[test]
fn a_tap_is_still_a_press() {
    let tapped = said(&[
        down(AT),
        drawn_after(Duration::ZERO),
        up(),
        drawn_after(LONG),
    ]);
    assert_eq!(tapped, [Said::Pressed]);
}

#[test]
fn a_finger_that_scrolls_opens_no_menu() {
    let far = Point::new(AT.x, AT.y + STRAY + 1.0);
    assert!(!said(&[down(AT), moved(far), drawn_after(LONG)]).contains(&Said::Menu));
    let near = Point::new(AT.x, AT.y + STRAY - 1.0);
    assert_eq!(
        said(&[down(AT), moved(near), drawn_after(LONG)]),
        [Said::Menu]
    );
}

#[test]
fn two_fingers_open_no_menu() {
    let second = Event::Touch(Touch::FingerPressed {
        id: Finger(2),
        position: AT,
    });
    assert!(!said(&[down(AT), second, drawn_after(LONG)]).contains(&Said::Menu));
}

#[test]
fn the_finger_can_tap_again_after_a_menu() {
    let held = [down(AT), drawn_after(LONG), up()];
    let tap = [down(AT), up()];
    assert_eq!(
        said(&[held.as_slice(), &tap].concat()),
        [Said::Menu, Said::Pressed]
    );
}
