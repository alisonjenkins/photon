//! Hiding the room list, and the rooms drawer in narrow and portrait windows, in the iced
//! window over the real core and its in-memory back-end.

mod support;

use iced::Size;
use photon_iced::panels::PanelMsg;
use photon_iced::shell::Message;
use support::{click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

fn signed_in_with_room() -> photon_iced::shell::Shell<photon_core::FakeCore> {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello")],
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

fn resize(shell: &mut photon_iced::shell::Shell<photon_core::FakeCore>, width: f32, height: f32) {
    send(
        shell,
        Message::Panels(PanelMsg::Resized(Size::new(width, height))),
    );
}

#[test]
fn the_button_hides_and_shows_the_room_list_once_a_room_is_open() {
    let mut shell = signed_in_with_room();
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Hide rooms"));
    click(&mut shell, "Hide rooms");
    assert!(!shows(&shell, "Rooms"), "the list is still drawn");
    click(&mut shell, "Show rooms");
    assert!(shows(&shell, "Rooms"));
}

#[test]
fn a_narrow_window_keeps_the_list_in_a_drawer_that_a_pick_closes() {
    let mut shell = signed_in_with_room();
    resize(&mut shell, 600.0, 800.0);
    assert!(shows(&shell, "General"), "no room open: the list shows");
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "General"), "the drawer closed on the pick");
    click(&mut shell, "Rooms");
    assert!(shows(&shell, "General"), "the button opened the drawer");
    assert!(shows(&shell, "Close rooms"));
}

#[test]
fn escape_closes_the_drawer() {
    let mut shell = signed_in_with_room();
    resize(&mut shell, 800.0, 1200.0);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Rooms");
    assert!(shows(&shell, "Close rooms"));
    send(
        &mut shell,
        Message::Cards(photon_iced::cards::CardsMsg::Dismiss),
    );
    assert!(shows(&shell, "Rooms") && !shows(&shell, "Close rooms"));
}
