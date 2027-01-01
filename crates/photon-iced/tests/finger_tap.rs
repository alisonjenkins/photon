//! A link in text opens under a finger as it does under the mouse.

use iced::mouse::{self, Button};
use iced::touch::{Event as Touch, Finger};
use iced::widget::{rich_text, span};
use iced::{Event, Point, Widget as _};
use iced_test::simulator;
use photon_iced::finger_tap::finger_tap;
use photon_iced::long_press::STRAY;

const FINGER: Finger = Finger(1);
const AT: Point = Point::new(5.0, 5.0);

const fn down(id: Finger) -> Event {
    Event::Touch(Touch::FingerPressed { id, position: AT })
}

const fn moved(position: Point) -> Event {
    Event::Touch(Touch::FingerMoved {
        id: FINGER,
        position,
    })
}

const fn up(position: Point) -> Event {
    Event::Touch(Touch::FingerLifted {
        id: FINGER,
        position,
    })
}

/// How often a link under the finger opens.
fn opened(events: &[Event]) -> usize {
    let link = rich_text([span("https://example.com").link("a link")])
        .on_link_click(|href: &str| href);
    let mut ui = simulator(finger_tap(link.boxed()));
    ui.point_at(AT);
    for event in events {
        let _ = ui.simulate([event.clone()]);
    }
    ui.into_messages().count()
}

#[test]
fn a_tap_opens_the_link_once() {
    assert_eq!(opened(&[down(FINGER), up(AT)]), 1);
}

#[test]
fn a_finger_that_scrolls_opens_nothing() {
    let far = Point::new(AT.x, AT.y + STRAY + 1.0);
    assert_eq!(opened(&[down(FINGER), moved(far), up(AT)]), 0);
    assert_eq!(opened(&[down(FINGER), up(far)]), 0, "no move was told");
}

#[test]
fn a_finger_taken_away_opens_nothing() {
    let lost = Event::Touch(Touch::FingerLost {
        id: FINGER,
        position: AT,
    });
    assert_eq!(opened(&[down(FINGER), lost, up(AT)]), 0);
}

#[test]
fn two_fingers_open_nothing() {
    assert_eq!(opened(&[down(FINGER), down(Finger(2)), up(AT)]), 0);
}

#[test]
fn the_mouse_still_opens_the_link_once() {
    let click = [
        Event::Mouse(mouse::Event::CursorMoved { position: AT }),
        Event::Mouse(mouse::Event::ButtonPressed(Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(Button::Left)),
    ];
    assert_eq!(opened(&click), 1);
}
