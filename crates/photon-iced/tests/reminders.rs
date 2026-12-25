//! Being reminded of a message in the window, over the real core and its in-memory back-end.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::scheduled::SendAt;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::remind::FORGET;
use photon_iced::remind::REMIND_ME;
use photon_iced::remind::RemindMsg;
use photon_iced::remind::TITLE;
use photon_iced::saved::SAVED_MESSAGES;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::TimelineMsg;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell_core_port;
use support::shows;

const GENERAL: &str = "!general:example.org";
/// 2026-07-01 12:00 UTC.
const NOON: u64 = 1_782_907_200_000;
const WAITS: &str = "Reminder on Wednesday 1 July 2026 at 13:00";
const GIVEN: &str = "You were reminded on Wednesday 1 July 2026 at 13:00";

const fn noon() -> u64 {
    NOON
}

const fn one() -> u64 {
    NOON.saturating_add(60 * 60 * 1000)
}

fn opened() -> (Shell<FakeCore>, Arc<FakeCore>, FakeClient) {
    let said = message_from_bob("m1", "the plan for Friday");
    let client = client().with_room(room(GENERAL, "General"), vec![said]);
    let (mut shell, core, _) = shell_core_port(client.clone());
    core.set_wall_clock(noon);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    (shell, core, client)
}

fn open_card(shell: &mut Shell<FakeCore>) {
    let menu = TimelineMsg::ToggleMenu(Arc::from("m1"));
    send(shell, Message::Timeline(menu));
    click(shell, REMIND_ME);
    assert!(shows(shell, TITLE));
}

fn press(shell: &mut Shell<FakeCore>, message: RemindMsg) {
    send(shell, Message::Remind(message));
}

#[test]
fn a_reminder_is_set_from_the_menu_and_listed_with_the_saved_messages() {
    let (mut shell, core, _) = opened();
    open_card(&mut shell);
    assert!(!shows(&shell, FORGET), "there is none yet");
    press(&mut shell, RemindMsg::Pick(SendAt::At(one())));
    assert!(!shows(&shell, TITLE), "the card stayed open");
    click(&mut shell, SAVED_MESSAGES);
    assert!(shows(&shell, WAITS));

    press(&mut shell, RemindMsg::Look);
    assert!(shows(&shell, WAITS), "it came too soon");
    core.set_wall_clock(one);
    press(&mut shell, RemindMsg::Look);
    assert!(shows(&shell, GIVEN));
}

#[test]
fn a_reminder_is_dropped_from_its_card() {
    let (mut shell, _, _) = opened();
    open_card(&mut shell);
    press(&mut shell, RemindMsg::Pick(SendAt::At(one())));
    open_card(&mut shell);
    assert!(shows(&shell, WAITS));
    click(&mut shell, FORGET);
    assert!(!shows(&shell, TITLE));
    click(&mut shell, SAVED_MESSAGES);
    assert!(shows(&shell, "Bob in General"), "it is still saved");
    assert!(!shows(&shell, WAITS));
}

#[test]
fn a_typed_time_that_is_none_is_refused_on_the_card() {
    let (mut shell, _, _) = opened();
    open_card(&mut shell);
    press(&mut shell, RemindMsg::Typed("soon".to_owned()));
    click(&mut shell, "Set");
    let why = photon_api::scheduled::NotScheduled::NotATime.to_string();
    assert!(shows(&shell, &why));
}
