//! A finger moves a list wherever it lands on it, and the list glides on when it lets go.

#![allow(clippy::expect_used)]

use iced::advanced::widget::Id;
use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, scroll_to};
use iced::advanced::widget::operation::{Animation, Operation, Scrollable};
use iced::time::{Duration, Instant};
use iced::touch::{Event as Touch, Finger};
use iced::widget::{column, scrollable, space, text};
use iced::{Element, Event, Point, Rectangle, Size, Vector, Widget as _, window};
use iced_test::{Simulator, simulator};
use photon_iced::fling::{PAUSE, fling};
use photon_iced::focusable_button::focusable_button;

const FINGER: Finger = Finger(1);
const AT: Point = Point::new(20.0, 400.0);
/// A glide has long ended by then.
const LONG: Duration = Duration::from_secs(600);
const FRAME: Duration = Duration::from_millis(16);

/// Rows that each say their number when pressed, far more than fit the window.
fn list<'a>() -> Simulator<'a, u32> {
    let rows = (0_u32..100).map(|row| -> Element<'a, u32> {
        focusable_button(column![text("A row"), space().height(80)], row)
            .width(iced::Fill)
            .boxed()
    });
    let rows = scrollable(column(rows)).id(Id::new("rows")).height(600);
    let mut ui = simulator(fling(rows.boxed()));
    ui.point_at(AT);
    ui
}

const fn at(y: f32) -> Point {
    Point::new(AT.x, y)
}

const fn down() -> Event {
    Event::Touch(Touch::FingerPressed {
        id: FINGER,
        position: AT,
    })
}

const fn moved(to: Point) -> Event {
    Event::Touch(Touch::FingerMoved {
        id: FINGER,
        position: to,
    })
}

const fn up(from: Point) -> Event {
    Event::Touch(Touch::FingerLifted {
        id: FINGER,
        position: from,
    })
}

fn drawn_after(wait: Duration) -> Event {
    let then = Instant::now().checked_add(wait).expect("a time not far on");
    Event::Window(window::Event::RedrawRequested(then))
}

#[derive(Default)]
struct Offset(f32);

impl Operation for Offset {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content: Size,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.0 = translation.y;
    }
}

/// Where the list is, which it says only once it has been drawn there.
fn offset(ui: &mut Simulator<'_, u32>) -> f32 {
    let _ = ui.simulate([drawn_after(Duration::ZERO)]);
    let mut offset = Offset::default();
    ui.operate(&mut offset);
    offset.0
}

/// The finger flicks the list up, towards its end.
fn flick(ui: &mut Simulator<'_, u32>) {
    let _ = ui.simulate([down(), moved(at(350.0)), moved(at(250.0)), up(at(250.0))]);
}

#[test]
fn a_drag_that_starts_on_a_row_moves_the_list_and_presses_nothing() {
    let mut ui = list();
    let _ = ui.simulate([down(), moved(at(350.0)), moved(at(300.0))]);
    let moved_by = offset(&mut ui);
    assert!((80.0..=100.0).contains(&moved_by), "moved by {moved_by}");
    let _ = ui.simulate([up(at(300.0))]);
    assert_eq!(ui.into_messages().count(), 0);
}

#[test]
fn a_tap_still_presses_a_row() {
    let mut ui = list();
    let _ = ui.simulate([down(), moved(at(396.0)), up(at(396.0))]);
    assert!(offset(&mut ui).abs() < 1.0);
    assert_eq!(ui.into_messages().count(), 1);
}

#[test]
fn a_flicked_list_glides_on_and_comes_to_rest() {
    let mut ui = list();
    flick(&mut ui);
    let let_go = offset(&mut ui);
    let _ = ui.simulate([drawn_after(FRAME.saturating_mul(4))]);
    let gliding = offset(&mut ui);
    assert!(gliding > let_go + 10.0, "from {let_go} to {gliding}");
    let _ = ui.simulate([drawn_after(LONG)]);
    let rest = offset(&mut ui);
    let _ = ui.simulate([drawn_after(LONG.saturating_mul(2))]);
    assert!((offset(&mut ui) - rest).abs() < 1.0);
}

#[test]
fn a_finger_that_rests_before_it_lets_go_leaves_the_list_there() {
    let mut ui = list();
    let _ = ui.simulate([down(), moved(at(350.0)), moved(at(250.0))]);
    std::thread::sleep(PAUSE.saturating_mul(2));
    let _ = ui.simulate([up(at(250.0))]);
    let let_go = offset(&mut ui);
    let _ = ui.simulate([drawn_after(LONG)]);
    assert!((offset(&mut ui) - let_go).abs() < 1.0);
}

#[test]
fn a_finger_on_a_gliding_list_only_stops_it() {
    let mut ui = list();
    flick(&mut ui);
    let _ = ui.simulate([drawn_after(FRAME), down(), up(AT)]);
    let caught = offset(&mut ui);
    let _ = ui.simulate([drawn_after(LONG)]);
    assert!((offset(&mut ui) - caught).abs() < 1.0);
    assert_eq!(ui.into_messages().count(), 0);
}

#[test]
fn a_tap_presses_a_row_once_the_glide_has_reached_the_end() {
    let mut ui = list();
    // Down, towards the start, where the list is already.
    let _ = ui.simulate([down(), moved(at(450.0)), moved(at(550.0)), up(at(550.0))]);
    let _ = ui.simulate([drawn_after(FRAME), drawn_after(FRAME.saturating_mul(2))]);
    let _ = ui.simulate([down(), up(AT)]);
    assert_eq!(ui.into_messages().count(), 1);
}

#[test]
fn a_jump_to_a_place_in_the_list_ends_the_glide() {
    let mut ui = list();
    flick(&mut ui);
    let _ = ui.simulate([drawn_after(FRAME)]);
    let place = AbsoluteOffset {
        x: None,
        y: Some(2000.0),
    };
    ui.operate(&mut scroll_to::<()>(
        Id::new("rows"),
        place,
        Animation::Instant,
    ));
    let _ = ui.simulate([drawn_after(LONG)]);
    let shown = offset(&mut ui);
    assert!((shown - 2000.0).abs() < 1.0, "at {shown}");
}
