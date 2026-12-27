//! Sending a message later in the window, over the real core and its in-memory back-end.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use photon_api::RoomId;
use photon_api::scheduled::ScheduledApi;
use photon_api::scheduled::ScheduledState;
use photon_api::scheduled::SendAt;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::composer::ComposerMsg;
use photon_iced::send_later::DELETE;
use photon_iced::send_later::EDIT;
use photon_iced::send_later::SEE;
use photon_iced::send_later::SEND_LATER;
use photon_iced::send_later::SEND_NOW;
use photon_iced::send_later::SendLaterMsg;
use photon_iced::send_later::TITLE;
use photon_iced::send_later::WAITING;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::has_button;
use support::room;
use support::send;
use support::shell_core_port;
use support::shows;

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";
const ONE_WAITS: &str = "1 message waits to be sent later.";

const NOON: u64 = 1_782_907_200_000;

const fn noon() -> u64 {
    NOON
}

/// When what was put aside for an hour from noon is due.
const fn one() -> u64 {
    NOON.saturating_add(60 * 60 * 1000)
}

const fn evening() -> u64 {
    NOON.saturating_add(8 * 60 * 60 * 1000)
}

fn two_rooms() -> FakeClient {
    client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(RANDOM, "Random"), Vec::new())
}

/// One launch of the app at `now`, with General open.
fn launch(client: &FakeClient, now: fn() -> u64) -> (Shell<FakeCore>, Arc<FakeCore>) {
    let (mut shell, core, _) = shell_core_port(client.clone());
    core.set_wall_clock(now);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    (shell, core)
}

fn write(shell: &mut Shell<FakeCore>, text: &str) {
    for c in text.chars() {
        let edit = Action::Edit(Edit::Insert(c));
        send(shell, Message::Composer(ComposerMsg::Edit(edit)));
    }
}

fn press(shell: &mut Shell<FakeCore>, message: SendLaterMsg) {
    send(shell, Message::SendLater(message));
}

/// "Lunch?" written in General and put aside for an hour.
fn put_aside(shell: &mut Shell<FakeCore>) {
    write(shell, "Lunch?");
    click(shell, SEND_LATER);
    let hour = SendAt::At(one());
    press(shell, SendLaterMsg::Pick(hour));
}

#[test]
fn a_message_put_aside_leaves_the_composer_and_goes_at_its_time() {
    let (mut shell, core) = launch(&two_rooms(), noon);
    assert!(!has_button(&shell, SEND_LATER), "there is nothing to send yet");
    put_aside(&mut shell);
    assert!(!shows(&shell, TITLE), "the card stayed open");
    assert_eq!(shell.gui().composer_area().text(), "");
    assert!(shows(&shell, ONE_WAITS));

    press(&mut shell, SendLaterMsg::Look);
    assert!(shows(&shell, ONE_WAITS), "it went too soon");
    core.set_wall_clock(one);
    press(&mut shell, SendLaterMsg::Look);
    assert!(!shows(&shell, ONE_WAITS));
    assert!(shows(&shell, "Lunch?"), "it is not in the room");
}

#[test]
fn a_typed_time_that_is_none_is_refused_and_the_text_stays() {
    let (mut shell, _) = launch(&two_rooms(), noon);
    write(&mut shell, "Lunch?");
    click(&mut shell, SEND_LATER);
    press(&mut shell, SendLaterMsg::Typed("soon".to_owned()));
    click(&mut shell, "Set");
    let why = photon_api::scheduled::NotScheduled::NotATime.to_string();
    assert!(shows(&shell, &why));
    assert_eq!(shell.gui().composer_area().text(), "Lunch?");
}

#[test]
fn one_that_waits_is_edited_in_the_room_it_is_for() {
    let client = two_rooms();
    let (mut shell, _) = launch(&client, noon);
    put_aside(&mut shell);

    let (mut shell, _) = launch(&client, noon);
    assert!(shows(&shell, ONE_WAITS), "it was lost in the restart");
    send(&mut shell, Message::OpenRoom(RoomId::new(RANDOM)));
    click(&mut shell, SEE);
    assert!(shows(&shell, WAITING));
    click(&mut shell, EDIT);
    assert!(!shows(&shell, ONE_WAITS));
    assert_eq!(shell.gui().open_room_id(), Some(&RoomId::new(GENERAL)));
    assert_eq!(shell.gui().composer_area().text(), "Lunch?");
}

#[test]
fn one_missed_while_the_app_was_closed_asks_the_user() {
    let client = two_rooms();
    let (mut shell, _) = launch(&client, noon);
    put_aside(&mut shell);

    let (mut shell, core) = launch(&client, evening);
    press(&mut shell, SendLaterMsg::Look);
    let state = core.scheduled().snapshot().rows.first().map(|row| row.state);
    assert_eq!(state, Some(ScheduledState::Missed));
    assert!(shows(&shell, "1 message was not sent at its time."));
    assert!(!shows(&shell, "Lunch?"), "it was sent hours late");
    click(&mut shell, SEE);
    click(&mut shell, SEND_NOW);
    press(&mut shell, SendLaterMsg::Close);
    assert!(shows(&shell, "Lunch?"));
}

#[test]
fn one_deleted_is_gone() {
    let (mut shell, core) = launch(&two_rooms(), noon);
    put_aside(&mut shell);
    click(&mut shell, SEE);
    click(&mut shell, DELETE);
    press(&mut shell, SendLaterMsg::Close);
    assert!(core.scheduled().snapshot().rows.is_empty());
    assert!(!shows(&shell, ONE_WAITS));
}
