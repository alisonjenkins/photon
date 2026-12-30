//! Selecting text with the mouse and copying it, as the iced runtime does.

use iced::advanced::widget::Operation as _;
use iced::advanced::widget::operation;
use iced::mouse;
use iced::{Event, Point};
use photon_iced::shell::Message;

/// What the runtime's Ctrl+C would put on the clipboard: every selected text, joined.
pub fn copied(ui: &mut iced_test::Simulator<'_, Message>) -> String {
    let mut copy = operation::text::copy();
    ui.operate(&mut operation::black_box(&mut copy));
    match copy.finish() {
        operation::Outcome::Some(text) => text,
        _ => String::new(),
    }
}

/// Press at `from`, drag to `to` and let go, as the user selects with the mouse.
pub fn drag(ui: &mut iced_test::Simulator<'_, Message>, from: Point, to: Point) {
    ui.point_at(from);
    let _ = ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    ui.point_at(to);
    let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: to })]);
    let _ = ui.simulate([Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
}
