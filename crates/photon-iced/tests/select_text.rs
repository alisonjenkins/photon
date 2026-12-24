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
use photon_api::DraftId;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::drafts::DraftsApi;
use photon_core::FakeCore;
use photon_iced::composer::ComposerMsg;
use photon_iced::shell::{Message, Shell};
use photon_iced::timeline::TimelineMsg;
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

/// Start a reply to `$m0` with `selected` selected on screen.
fn reply(shell: &mut Shell<FakeCore>, selected: &str) {
    let event = EventId::new("$m0");
    let sender = "Bob".into();
    send(shell, Message::Timeline(TimelineMsg::Reply { event: event.clone(), sender }));
    let selected = selected.to_owned();
    send(shell, Message::Composer(ComposerMsg::Quote { event, selected }));
}

fn written(shell: &Shell<FakeCore>) -> String {
    let core = shell.core();
    let room = DraftId::Composer(RoomId::new(GENERAL));
    core.draft(&room).text.to_string()
}

#[test]
fn pressing_reply_keeps_the_selection_it_quotes() {
    let mut shell = opened(&["shall we have lunch"]);
    click(&mut shell, "⋯");
    let mut ui = simulator(shell.view());
    let words = ui.find("shall we have lunch").expect("the message").bounds();
    let y = words.center_y();
    drag(&mut ui, Point::new(words.x + 0.5, y), Point::new(words.x + words.width / 2.0, y));
    let selected = copied(&mut ui);
    assert!(!selected.is_empty() && "shall we have lunch".starts_with(&selected));

    ui.click("Reply").expect("Reply is on screen");
    assert_eq!(copied(&mut ui), selected);
    let replied = ui
        .into_messages()
        .any(|message| matches!(message, Message::Timeline(TimelineMsg::Reply { .. })));
    assert!(replied);
}

#[test]
fn the_selected_part_of_the_message_is_quoted_in_the_reply() {
    let mut shell = opened(&["shall we have lunch", "or supper"]);
    reply(&mut shell, "");
    assert_eq!(written(&shell), "", "nothing was selected");
    reply(&mut shell, "supper");
    assert_eq!(written(&shell), "", "another message's words were quoted");
    reply(&mut shell, "have lunch");
    assert_eq!(written(&shell), "> have lunch\n\n");
}
