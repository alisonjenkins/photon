//! Going to a day in the iced window, over the real core and its in-memory back-end.

#![allow(clippy::expect_used)]

mod support;

use photon_api::RoomId;
use photon_api::jump_date::DayNotFound;
use photon_client::ItemBody;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::jump_date::JumpDateMsg;
use photon_iced::jump_date::TITLE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const DAY_MS: u64 = 86_400_000;
/// Noon UTC on 14 November 2023.
const LAST: u64 = 1_699_963_200_000;

/// `m0` to `m29`, one a day, up to 14 November 2023.
fn a_month() -> Vec<TimelineItem> {
    (0..30_u64)
        .map(|at| {
            let mut item = message_from_bob(&format!("m{at}"), &format!("said on day {at}"));
            if let ItemBody::Event(event) = &mut item.body {
                event.timestamp_ms = LAST.saturating_sub(DAY_MS.saturating_mul(29_u64.saturating_sub(at)));
            }
            item
        })
        .collect()
}

/// General open at its newest messages, with the card up.
fn with_card() -> (Shell<FakeCore>, FakeClient) {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_history(GENERAL, a_month());
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::JumpDate(JumpDateMsg::Open));
    assert!(shows(&shell, TITLE), "the card did not open");
    (shell, client)
}

/// The message last gone to.
fn at(shell: &Shell<FakeCore>) -> Option<String> {
    use photon_api::timeline::TimelineApi as _;
    let timeline = shell.core().timeline().snapshot();
    timeline.jump.as_ref().map(|jump| jump.event.to_string())
}

#[test]
fn a_typed_day_goes_to_its_first_message() {
    let (mut shell, _client) = with_card();
    send(&mut shell, Message::JumpDate(JumpDateMsg::Typed("2023-10-20".to_owned())));
    click(&mut shell, "Go");
    assert!(!shows(&shell, TITLE), "the card stayed open");
    // Day 0 is 16 October.
    assert_eq!(at(&shell).as_deref(), Some("$m4"));
}

#[test]
fn the_beginning_is_the_first_message_and_a_quiet_week_the_last() {
    let (mut shell, _client) = with_card();
    click(&mut shell, "The beginning");
    assert_eq!(at(&shell).as_deref(), Some("$m0"));
    send(&mut shell, Message::JumpDate(JumpDateMsg::Open));
    click(&mut shell, "Last week");
    assert_eq!(at(&shell).as_deref(), Some("$m29"));
}

#[test]
fn what_is_no_day_or_has_no_message_is_said_on_the_card() {
    let (mut shell, client) = with_card();
    send(&mut shell, Message::JumpDate(JumpDateMsg::Typed("soon".to_owned())));
    click(&mut shell, "Go");
    assert!(shows(&shell, &DayNotFound::NotADay.to_string()));

    client.fail_next(Operation::EventNear, "no such endpoint");
    click(&mut shell, "Yesterday");
    assert!(shows(&shell, &DayNotFound::NoMessage.to_string()));
    assert_eq!(at(&shell), None);
}

#[test]
fn an_answer_that_comes_after_escape_goes_nowhere() {
    let (mut shell, _client) = with_card();
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, TITLE));
    let late = Ok(photon_api::EventId::new("$m0"));
    let room = RoomId::new(GENERAL);
    send(&mut shell, Message::JumpDate(JumpDateMsg::Found(room, late)));
    assert_eq!(at(&shell), None);
}

#[test]
fn a_day_heading_opens_the_card() {
    let today = TimelineItem {
        id: "today".to_owned(),
        body: ItemBody::DateDivider { timestamp_ms: LAST },
    };
    let items = vec![today, message_from_bob("m1", "hello")];
    let mut shell = shell(client().with_room(room(GENERAL, "General"), items));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, TITLE));
    let day = {
        use photon_api::timeline::TimelineApi as _;
        let timeline = shell.core().timeline().snapshot();
        let newest = timeline.rows.iter().rev().find_map(|row| row.day.clone());
        newest.expect("a day heading").to_string()
    };
    click(&mut shell, &day);
    assert!(shows(&shell, TITLE));
}
