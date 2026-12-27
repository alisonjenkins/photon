//! The messages stay where they were scrolled to while things open and close around them.

mod support;

use iced::Point;
use iced::Rectangle;
use iced::Size;
use iced::Theme;
use iced::mouse::ScrollDelta;
use iced_test::Simulator;
use photon_api::jump::JumpFailed;
use photon_core::FakeCore;
use photon_iced::jump::JumpMsg;
use photon_iced::panels::PanelMsg;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;

/// A signed-in shell with sixty messages in its open room, after `then`.
fn after(then: &[Message]) -> Shell<FakeCore> {
    let messages = (0..60).map(|at| message_from_bob(&format!("m{at}"), &format!("message {at}.")));
    let general = room("!general:example.org", "General");
    let mut shell = shell(client().with_room(general, messages.collect()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    for message in then {
        send(&mut shell, message.clone());
    }
    shell
}

fn place<'a>(ui: &mut Simulator<'a, Message>, text: &str) -> Option<Rectangle> {
    ui.find(text).ok()?.visible_bounds()
}

/// Where a message scrolled into view is in the window, before and after `then`.
fn places(then: &[Message]) -> (Option<Rectangle>, Option<Rectangle>) {
    const SEEN: &str = "message 45.";
    let (before, after) = (after(&[]), after(then));
    let size = Size::new(1200.0, 800.0);
    let mut ui = Simulator::with_size(iced::Settings::default(), size, before.view());
    ui.draw(&Theme::Dark);
    ui.point_at(Point::new(800.0, 300.0));
    ui.scroll(ScrollDelta::Pixels { x: 0.0, y: 500.0 });
    ui.draw(&Theme::Dark);
    let was = place(&mut ui, SEEN);
    let mut ui = ui.rebuild(after.view());
    ui.draw(&Theme::Dark);
    // Nothing behind a card can be found: close it again.
    let mut ui = ui.rebuild(before.view());
    ui.draw(&Theme::Dark);
    (was, place(&mut ui, SEEN))
}

#[test]
fn a_card_that_opens_and_closes_leaves_the_messages_where_they_were() {
    let (was, is) = places(&[Message::Settings(SettingsMsg::Toggle)]);
    assert!(was.is_some(), "the message is not in view");
    assert_eq!(is, was);
}

#[test]
fn a_notice_that_comes_and_goes_leaves_them_too() {
    let gone = Message::Jump(JumpMsg::Shown(Err(JumpFailed::NotFound)));
    let (was, is) = places(&[gone]);
    assert!(was.is_some(), "the message is not in view");
    assert_eq!(is, was);
}

#[test]
fn hiding_the_rooms_leaves_them_too() {
    let (was, is) = places(&[Message::Panels(PanelMsg::ToggleRooms)]);
    assert!(was.is_some(), "the message is not in view");
    assert_eq!(is, was);
}
