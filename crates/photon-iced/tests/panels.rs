//! Hiding the room list, the narrow layouts and the rooms drawer in a call, in the iced
//! window over the real core and its in-memory back-end.

mod support;

use iced::Size;
use photon_api::calls::{CallStatus, CallVm};
use photon_api::frontend::CallView;
use photon_core::FakeCore;
use photon_iced::panels::{Divider, PanelMsg};
use photon_iced::shell::{Message, Shell};
use support::{click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
/// The room list's heading, drawn only while the list is: the title of the rail entry it
/// shows, Home to start with.
const LIST: &str = "Home";

fn signed_in_with_room() -> Shell<FakeCore> {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello")],
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

fn resize(shell: &mut Shell<FakeCore>, width: f32, height: f32) {
    send(
        shell,
        Message::Panels(PanelMsg::Resized(Size::new(width, height))),
    );
}

fn open_general(shell: &mut Shell<FakeCore>) {
    click(shell, "General");
    send(shell, Message::CoreChanged);
}

/// Show the GUI a held call, as the core would once one is joined.
fn in_a_call(shell: &mut Shell<FakeCore>) {
    shell.gui().call_area().show_call(&CallVm {
        status: CallStatus::Connected,
        ..CallVm::default()
    });
}

#[test]
fn a_phone_shows_the_rooms_and_then_the_picked_room_alone() {
    let mut shell = signed_in_with_room();
    resize(&mut shell, 390.0, 780.0);
    assert!(shows(&shell, LIST));
    assert!(shows(&shell, "Settings"));
    assert!(!shows(&shell, "Close rooms"), "there is nothing behind the list");
    open_general(&mut shell);
    assert!(!shows(&shell, LIST), "the chat has the window");
    assert!(shows(&shell, "hello"));
    click(&mut shell, "Open rooms");
    assert!(shows(&shell, LIST));
    open_general(&mut shell);
    assert!(!shows(&shell, LIST), "picking the same room goes back to it");
}

#[test]
fn the_button_hides_and_shows_the_room_list_once_a_room_is_open() {
    let mut shell = signed_in_with_room();
    resize(&mut shell, 1280.0, 800.0);
    open_general(&mut shell);
    assert!(shows(&shell, "Hide rooms"));
    click(&mut shell, "Hide rooms");
    assert!(!shows(&shell, LIST), "the list is still drawn");
    click(&mut shell, "Show rooms");
    assert!(shows(&shell, LIST));
}

#[test]
fn a_narrow_window_keeps_the_list_above_the_chat_where_the_button_hides_it() {
    let mut shell = signed_in_with_room();
    resize(&mut shell, 600.0, 900.0);
    open_general(&mut shell);
    assert!(shows(&shell, LIST), "the list is above the chat");
    click(&mut shell, "Hide rooms");
    assert!(!shows(&shell, LIST));
    assert!(shows(&shell, "Show rooms"));
}

#[test]
fn a_narrow_call_keeps_the_list_in_a_drawer_that_a_pick_closes() {
    let mut shell = signed_in_with_room();
    resize(&mut shell, 600.0, 900.0);
    open_general(&mut shell);
    in_a_call(&mut shell);
    assert!(!shows(&shell, LIST), "the stage and chat fill the window");
    click(&mut shell, "Open rooms");
    assert!(shows(&shell, LIST), "the button opened the drawer");
    assert!(shows(&shell, "Close rooms"));
    click(&mut shell, "General");
    assert!(!shows(&shell, LIST), "the drawer closed on the pick");
    assert!(shows(&shell, "Open rooms"));
}

#[test]
fn escape_closes_the_drawer() {
    let mut shell = signed_in_with_room();
    resize(&mut shell, 700.0, 1200.0);
    open_general(&mut shell);
    in_a_call(&mut shell);
    click(&mut shell, "Open rooms");
    assert!(shows(&shell, "Close rooms"));
    send(
        &mut shell,
        Message::Cards(photon_iced::cards::CardsMsg::Dismiss),
    );
    assert!(shows(&shell, "Open rooms") && !shows(&shell, "Close rooms"));
}

#[test]
fn a_wide_call_keeps_the_list_and_drags_the_chat() {
    let mut shell = signed_in_with_room();
    resize(&mut shell, 1920.0, 1080.0);
    open_general(&mut shell);
    in_a_call(&mut shell);
    assert!(
        shows(&shell, LIST),
        "the list keeps its column beside the stage"
    );
    send(&mut shell, Message::Panels(PanelMsg::Grab(Divider::Chat)));
    assert!(shell.gui().panels().dragging());
    send(&mut shell, Message::Panels(PanelMsg::Moved(1300.0)));
    send(&mut shell, Message::Panels(PanelMsg::Released));
    assert_eq!(
        shell.gui().panels().prefs().call_chat_width,
        Some(1920.0 - 16.0 - 5.0 - 1300.0)
    );
}

#[test]
fn a_call_draws_its_stage_beside_the_chat_and_beside_the_drawer() {
    let mut shell = signed_in_with_room();
    resize(&mut shell, 1920.0, 1080.0);
    open_general(&mut shell);
    in_a_call(&mut shell);
    assert!(shows(&shell, "In the call."), "the stage is not drawn");
    // Too narrow for the list's column beside the stage: the drawer covers the chat only.
    resize(&mut shell, 1100.0, 800.0);
    click(&mut shell, "Open rooms");
    assert!(shows(&shell, LIST) && shows(&shell, "In the call."));
}

#[test]
fn a_narrow_call_draws_its_stage_above_the_chat() {
    let mut shell = signed_in_with_room();
    resize(&mut shell, 600.0, 900.0);
    open_general(&mut shell);
    in_a_call(&mut shell);
    assert!(shows(&shell, "In the call.") && shows(&shell, "hello"));
}
