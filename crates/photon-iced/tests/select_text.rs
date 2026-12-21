//! A message's words can be selected with the mouse, across messages, and copied (spec 017
//! T097, row 37). iced's own text selection does it (research R2): a drag over the timeline
//! selects, and Ctrl+C (Cmd+C on macOS) copies what is selected, messages joined by line
//! breaks. These tests drive the same selection and copy operations the iced runtime runs.
#![allow(clippy::expect_used)]

mod support;

use iced::advanced::widget::Operation as _;
use iced::advanced::widget::operation;
use iced::mouse;
use iced::{Event, Point};
use iced_test::simulator;
use photon_core::FakeCore;
use photon_iced::shell::{Message, Shell};
use support::{click, client, message_from_bob, room, send};

const GENERAL: &str = "!general:example.org";

/// A signed-in shell with General open, showing `bodies` from Bob, in order.
fn opened(bodies: &[&str]) -> Shell<FakeCore> {
    let items = bodies
        .iter()
        .enumerate()
        .map(|(n, body)| message_from_bob(&format!("m{n}"), body))
        .collect();
    let mut shell = support::shell(client().with_room(room(GENERAL, "General"), items));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

/// What the runtime's Ctrl+C would put on the clipboard: every selected text, joined.
fn copied(ui: &mut iced_test::Simulator<'_, Message>) -> String {
    let mut copy = operation::text::copy();
    ui.operate(&mut operation::black_box(&mut copy));
    match copy.finish() {
        operation::Outcome::Some(text) => text,
        _ => String::new(),
    }
}

/// Press at `from`, drag to `to` and let go, as the user selects with the mouse.
fn drag(ui: &mut iced_test::Simulator<'_, Message>, from: Point, to: Point) {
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

#[test]
fn a_drag_across_two_messages_selects_both_and_copy_joins_them_by_lines() {
    let shell = opened(&["first words", "second words"]);
    let mut ui = simulator(shell.view());
    let first = ui.find("first words").expect("the first message").bounds();
    let second = ui
        .find("second words")
        .expect("the second message")
        .bounds();
    assert!(
        copied(&mut ui).is_empty(),
        "nothing is selected before a drag"
    );

    drag(
        &mut ui,
        Point::new(first.x + 0.5, first.center_y()),
        Point::new(second.x + second.width - 0.5, second.center_y()),
    );

    assert_eq!(copied(&mut ui), "first words\nsecond words");
}

#[test]
fn only_message_words_are_selectable_not_names_times_or_buttons() {
    let shell = opened(&["just this", "and a link https://example.org here"]);
    let mut ui = simulator(shell.view());
    ui.operate(&mut operation::black_box(&mut operation::text::select_all()));
    assert_eq!(
        copied(&mut ui),
        "just this\nand a link https://example.org here",
        "a body with a link is selectable too; nothing else is"
    );
}
