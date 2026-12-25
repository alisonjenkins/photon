//! Planning a call and answering one in the iced window, over the real core and its in-memory
//! back-end.

#![allow(clippy::expect_used)]

mod support;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::reminders::RemindersApi as _;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_core::runtime::unix_now_ms;
use photon_iced::planned_calls::JOIN;
use photon_iced::planned_calls::OVER;
use photon_iced::planned_calls::PLAN;
use photon_iced::planned_calls::PlannedCallMsg;
use photon_iced::planned_calls::SEND_PLAN;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::planned_call;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// General open, with `items` in it.
fn opened(items: Vec<TimelineItem>) -> (Shell<FakeCore>, FakeClient) {
    let client = client().with_room(room(GENERAL, "General"), items);
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    (shell, client)
}

#[test]
fn a_call_is_planned_on_its_card_and_shows_in_the_room() {
    let (mut shell, client) = opened(Vec::new());
    click(&mut shell, PLAN);
    let typed = |message| Message::PlannedCall(message);
    send(&mut shell, typed(PlannedCallMsg::Title("Standup".to_owned())));
    send(&mut shell, typed(PlannedCallMsg::Time("some day".to_owned())));
    click(&mut shell, SEND_PLAN);
    assert!(
        shows(
            &shell,
            "Write a time such as 17:30, or a day and a time such as 2026-12-25 09:00."
        ),
        "a time that is none is sent"
    );

    send(&mut shell, typed(PlannedCallMsg::Pick(0)));
    client.fail_next(Operation::PlanCall, "no");
    click(&mut shell, SEND_PLAN);
    assert!(shows(&shell, "The call could not be planned. The log has details."));

    click(&mut shell, SEND_PLAN);
    assert!(!shows(&shell, SEND_PLAN), "the card stays open");
    assert!(shows(&shell, "Standup"));
}

#[test]
fn a_press_answers_and_another_changes_or_takes_back_the_answer() {
    let (mut shell, _) = opened(vec![planned_call("plan", "Standup")]);
    assert!(shows(&shell, "Standup") && shows(&shell, JOIN));

    click(&mut shell, "Going 0");
    assert!(shows(&shell, "Going 1") && shows(&shell, "Can't go 0"));
    click(&mut shell, "Can't go 0");
    assert!(shows(&shell, "Going 0") && shows(&shell, "Can't go 1"));
    click(&mut shell, "Can't go 1");
    assert!(shows(&shell, "Going 0") && shows(&shell, "Can't go 0"));
}

#[test]
fn who_is_going_is_reminded_until_they_are_not() {
    let mut item = planned_call("plan", "Standup");
    if let ItemBody::Event(event) = &mut item.body
        && let ItemContent::PlannedCall(plan) = &mut event.content
    {
        plan.starts_ms = unix_now_ms().saturating_add(60 * 60 * 1000);
    }
    let (mut shell, client) = opened(vec![item]);
    shell.core().set_wall_clock(unix_now_ms);
    let line = |shell: &Shell<FakeCore>| {
        let reminders = shell.core().reminders().snapshot();
        let row = reminders.of(&EventId::new("$plan")).filter(|row| row.waits);
        row.map(|row| row.line.to_string())
    };
    click(&mut shell, "Going 0");
    let reminder = line(&shell).expect("who goes is reminded");
    assert!(shows(&shell, "Going 1") && shows(&shell, &reminder));
    click(&mut shell, "Can't go 0");
    assert!(shows(&shell, "Can't go 1") && !shows(&shell, &reminder));

    client.fail_next(Operation::SetSaved, "no");
    click(&mut shell, "Going 0");
    assert!(shows(&shell, "Going 1"), "the answer counts without a reminder");
    assert_eq!(line(&shell), None);
}

#[test]
fn a_call_whose_time_passed_cannot_be_answered_or_joined_from_its_card() {
    let mut item = planned_call("plan", "Standup");
    if let ItemBody::Event(event) = &mut item.body
        && let ItemContent::PlannedCall(plan) = &mut event.content
    {
        plan.starts_ms = 1_000;
    }
    let (shell, _) = opened(vec![item]);
    assert!(shows(&shell, OVER) && shows(&shell, "Going 0"));
    assert!(!shows(&shell, JOIN));
}
