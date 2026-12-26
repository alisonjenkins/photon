//! Acting on messages from the keyboard: Ctrl+Up picks the newest, the arrows go on from
//! there, and single keys act on the picked one.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use iced::keyboard::Modifiers;
use iced::window;
use photon_api::keymap::Key;
use photon_core::FakeCore;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::shortcuts::Pressed;
use photon_iced::timeline::DELETE_TITLE;
use photon_iced::timeline::TimelineMsg;
use photon_iced::timeline::VIEW_SOURCE;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// General open, with three messages of Bob's.
fn opened() -> Shell<FakeCore> {
    let said = ["one", "two", "three"].map(|body| message_from_bob(body, body));
    let client = client().with_room(room(GENERAL, "General"), said.to_vec());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

fn press(shell: &mut Shell<FakeCore>, key: Key) {
    let modifiers = Modifiers::empty();
    send(shell, Message::Pressed(Pressed { key, modifiers }));
}

fn pick(shell: &mut Shell<FakeCore>) {
    let (key, modifiers) = (Key::ArrowUp, Modifiers::CTRL);
    send(shell, Message::Pressed(Pressed { key, modifiers }));
}

/// The line that names the keys, for a message of someone else's.
const LINE: &str = "↑↓ move  ·  R reply  ·  T thread  ·  A react  ·  S select  ·  Enter more  ·  Esc back";

#[test]
fn the_arrows_pick_a_message_and_r_answers_it() {
    let mut shell = opened();
    press(&mut shell, Key::R);
    assert!(!shows(&shell, "Replying to Bob: three"), "no message was picked");
    pick(&mut shell);
    assert!(shows(&shell, LINE), "the keys are not named");
    press(&mut shell, Key::ArrowUp);
    press(&mut shell, Key::ArrowUp);
    press(&mut shell, Key::ArrowUp);
    press(&mut shell, Key::ArrowDown);
    press(&mut shell, Key::R);
    assert!(shows(&shell, "Replying to Bob: two"));
    assert!(!shows(&shell, LINE), "the message is still picked");
}

#[test]
fn escape_or_going_past_the_newest_goes_back_to_writing() {
    let mut shell = opened();
    pick(&mut shell);
    send(&mut shell, Message::Escape(window::Id::unique()));
    assert!(!shows(&shell, LINE));
    pick(&mut shell);
    press(&mut shell, Key::ArrowDown);
    assert!(!shows(&shell, LINE));
}

#[test]
fn enter_opens_the_menu_and_s_ticks_messages() {
    let mut shell = opened();
    pick(&mut shell);
    press(&mut shell, Key::Enter);
    assert!(shows(&shell, VIEW_SOURCE), "no menu");
    send(&mut shell, Message::Escape(window::Id::unique()));
    assert!(!shows(&shell, VIEW_SOURCE), "Escape left the menu open");
    assert!(shows(&shell, LINE), "Escape did more than close the menu");
    press(&mut shell, Key::Enter);
    press(&mut shell, Key::S);
    press(&mut shell, Key::ArrowUp);
    assert!(!shows(&shell, VIEW_SOURCE), "the menu stayed");
    press(&mut shell, Key::S);
    assert!(shows(&shell, "2 messages picked"));
}

#[test]
fn escape_closes_a_menu_the_mouse_opened() {
    let mut shell = opened();
    let row = Arc::from("two");
    send(&mut shell, Message::Timeline(TimelineMsg::ToggleMenu(row)));
    assert!(shows(&shell, VIEW_SOURCE), "the menu did not open");
    send(&mut shell, Message::Escape(window::Id::unique()));
    assert!(!shows(&shell, VIEW_SOURCE), "Escape left the menu open");
}

#[test]
fn a_key_for_what_the_user_may_not_do_does_nothing() {
    let mut shell = opened();
    pick(&mut shell);
    press(&mut shell, Key::D);
    press(&mut shell, Key::E);
    assert!(!shows(&shell, DELETE_TITLE));
    assert!(shows(&shell, LINE), "the message is no longer picked");
}
