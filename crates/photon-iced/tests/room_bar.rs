//! The buttons over the messages stay in view however long the room is.
#![allow(clippy::expect_used)]

mod support;

use iced_test::simulator;
use photon_iced::shell::Message;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;

const GENERAL: &str = "!general:example.org";

#[test]
fn a_long_room_keeps_its_buttons_in_view() {
    let said = (0..80).map(|at| message_from_bob(&format!("m{at}"), &format!("line {at}")));
    let mut shell = shell(client().with_room(room(GENERAL, "General"), said.collect()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    let mut ui = simulator(shell.view());
    let button = ui.find("Members").expect("no button for the members");
    let seen = button.visible_bounds();
    assert!(seen.is_some_and(|seen| seen.height > 10.0), "scrolled away: {seen:?}");
}
