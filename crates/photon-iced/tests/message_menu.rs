//! The menu of a message, opened by a right click on the message itself, which is also what a
//! finger held on it does. In the iced window over the real core and its in-memory back-end.
#![allow(clippy::panic, clippy::expect_used)]

mod support;

use iced::Event;
use iced::mouse;
use iced_test::simulator;
use photon_core::FakeCore;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::COPY_TEXT;
use photon_iced::timeline::REPLY_IN_THREAD;
use support::{client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const SAID: &str = "Shall we start?";

fn in_general() -> Shell<FakeCore> {
    let client = client().with_room(room(GENERAL, "General"), vec![message_from_bob("m1", SAID)]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    support::click(&mut shell, "General");
    assert!(shows(&shell, SAID));
    shell
}

fn right_click(shell: &mut Shell<FakeCore>, words: &str) {
    let messages: Vec<Message> = {
        let mut ui = simulator(shell.view());
        let at = ui
            .find(words)
            .unwrap_or_else(|error| panic!("no {words:?}: {error:?}"))
            .bounds()
            .center();
        ui.point_at(at);
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
        let _ = ui.simulate([press]);
        ui.into_messages().collect()
    };
    for message in messages {
        send(shell, message);
    }
}

#[test]
fn a_right_click_on_a_message_opens_its_menu() {
    let mut shell = in_general();
    assert!(!shows(&shell, REPLY_IN_THREAD));
    right_click(&mut shell, SAID);
    assert!(shows(&shell, REPLY_IN_THREAD));
    assert!(shows(&shell, "Reply"), "the quick actions are there too");
}

#[test]
fn another_right_click_closes_it() {
    let mut shell = in_general();
    right_click(&mut shell, SAID);
    right_click(&mut shell, SAID);
    assert!(!shows(&shell, REPLY_IN_THREAD));
}

#[test]
fn the_menu_copies_the_text_and_closes() {
    let mut shell = in_general();
    right_click(&mut shell, SAID);
    assert!(shows(&shell, COPY_TEXT));
    support::click(&mut shell, COPY_TEXT);
    assert!(!shows(&shell, COPY_TEXT), "the menu stayed open");
    assert!(shows(&shell, SAID));
}
