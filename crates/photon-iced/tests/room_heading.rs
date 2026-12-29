//! The line over the chat names the open room, and in a wide window holds the buttons of the
//! side panel's pages too.
#![allow(clippy::expect_used)]

mod support;

use iced::Size;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::panels::PanelMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

fn signed_in(width: f32) -> Shell<FakeCore> {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    let size = Size::new(width, 800.0);
    send(&mut shell, Message::Panels(PanelMsg::Resized(size)));
    shell
}

/// How far down the button called `name` is, if it is on show.
fn top_of(shell: &Shell<FakeCore>, name: &str) -> Option<f32> {
    support::named_button(shell.view(), name).map(|middle| middle.y)
}

#[test]
fn the_room_is_named_with_the_room_list_hidden() {
    let mut shell = signed_in(1280.0);
    click(&mut shell, "General");
    click(&mut shell, "Hide rooms");
    assert!(shows(&shell, "General"), "nothing says which room is open");
}

#[test]
fn the_buttons_about_the_room_are_on_the_line_of_its_name() {
    let mut shell = signed_in(1600.0);
    click(&mut shell, "General");
    let rooms = top_of(&shell, "Hide rooms").expect("the room list's button");
    for name in ["Voice call", "Plan a call", "Search", "Members", "Files", "Room info"] {
        let top = top_of(&shell, name).unwrap_or(f32::MAX);
        assert!((top - rooms).abs() < 1.0, "{name}: {top} beside {rooms}");
    }
    click(&mut shell, "Members");
    assert!(shows(&shell, "Close members"));
}

#[test]
fn a_narrow_chat_has_the_rest_of_them_in_a_menu() {
    let mut shell = signed_in(420.0);
    click(&mut shell, "General");
    assert!(shows(&shell, "Voice call") && shows(&shell, "Search"));
    assert!(!shows(&shell, "Members"), "there is no room for it");
    click(&mut shell, "More");
    assert!(shows(&shell, "Plan a call"));
    click(&mut shell, "Members");
    assert!(shows(&shell, "Close members"));
    assert!(!shows(&shell, "Plan a call"), "the menu stayed open");
}

#[test]
fn escape_closes_the_menu() {
    let mut shell = signed_in(420.0);
    click(&mut shell, "General");
    click(&mut shell, "More");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "Members"));
}

#[test]
fn the_topic_stands_after_the_name() {
    let mut general = room(GENERAL, "General");
    general.topic = Some("Plans\n  for the weekend ".to_owned());
    let mut shell = shell(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    assert!(shows(&shell, "Plans for the weekend"));
}
