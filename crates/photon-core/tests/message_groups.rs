//! Which messages go on from the one above, so that a GUI can leave out their sender.
#![allow(clippy::expect_used)]

use photon_client::Decryption;
use photon_client::EventItem;
use photon_client::EventRef;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::ReplyQuote;
use photon_client::Sender;
use photon_client::TimelineItem;
use photon_core::present::rows;

const MINUTE: u64 = 60_000;

fn said(id: &str, from: &str, minute: u64) -> EventItem {
    EventItem {
        event_ref: EventRef::Remote { event_id: format!("${id}") },
        sender: Sender {
            avatar: None,
            user_id: format!("@{from}:example.org"),
            display_name: Some(from.to_owned()),
        },
        timestamp_ms: minute.saturating_mul(MINUTE),
        content: ItemContent::Text { body: id.to_owned() },
        decryption: Decryption::Plain,
        send_state: None,
        thread_root: None,
        thread_replies: 0,
        in_reply_to: None,
        reactions: Vec::new(),
        edited: false,
        highlighted: false,
        formatted: None,
        readers: Vec::new(),
        mentions: Vec::new(),
    }
}

fn item(event: EventItem) -> TimelineItem {
    let EventRef::Remote { event_id } = &event.event_ref else {
        return TimelineItem { id: "echo".to_owned(), body: ItemBody::Event(Box::new(event)) };
    };
    TimelineItem { id: event_id.clone(), body: ItemBody::Event(Box::new(event)) }
}

fn go_on(items: &[TimelineItem]) -> Vec<bool> {
    rows(items).iter().map(|row| row.continues).collect()
}

#[test]
fn what_one_person_says_in_a_row_goes_on_from_the_first() {
    let items = [
        item(said("a", "alice", 0)),
        item(said("b", "alice", 1)),
        item(said("c", "alice", 6)),
        item(said("d", "bob", 6)),
        item(said("e", "alice", 7)),
    ];
    assert_eq!(go_on(&items), [false, true, true, false, false]);
}

#[test]
fn a_pause_or_a_new_day_starts_again() {
    let items = [
        item(said("a", "alice", 0)),
        item(said("b", "alice", 6)),
        TimelineItem {
            id: "day".to_owned(),
            body: ItemBody::DateDivider { timestamp_ms: 7 * MINUTE },
        },
        item(said("c", "alice", 7)),
        item(said("d", "alice", 8)),
    ];
    assert_eq!(go_on(&items), [false, false, false, true]);
}

#[test]
fn an_answer_says_who_wrote_it() {
    let mut answer = said("b", "alice", 1);
    answer.in_reply_to = Some(ReplyQuote { event_id: "$x".to_owned(), quoted: None });
    let items = [
        item(said("a", "alice", 0)),
        item(answer),
        item(said("c", "alice", 2)),
    ];
    assert_eq!(go_on(&items), [false, false, true]);
}
