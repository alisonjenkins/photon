//! Several messages of a room as one text.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::EventId;
use photon_client::ItemBody;
use photon_client::TimelineItem;
use photon_core::chat_log::chat_log;
use photon_core::present::rows;
use support::message_from_other;

/// 22:13 on Tuesday 14 November 2023, in UTC.
const FIRST: u64 = 1_700_000_000_000;
const DAY: u64 = 86_400_000;

fn said(id: &str, body: &str, at: u64) -> TimelineItem {
    let mut item = message_from_other(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        event.timestamp_ms = at;
    }
    item
}

fn day(at: u64) -> TimelineItem {
    TimelineItem {
        id: format!("day{at}"),
        body: ItemBody::DateDivider { timestamp_ms: at },
    }
}

fn picked(ids: &[&str]) -> Vec<EventId> {
    ids.iter().copied().map(EventId::new).collect()
}

#[test]
fn the_picked_messages_are_told_oldest_first_under_their_days() {
    let items = [
        day(FIRST),
        said("a", "hello", FIRST),
        said("b", "left out", FIRST),
        said("c", "two\nlines", FIRST),
        day(FIRST + DAY),
        said("d", "not picked", FIRST + DAY),
        said("e", "next day", FIRST + DAY),
    ];
    assert_eq!(
        chat_log(&rows(&items), &picked(&["$e", "$a", "$c", "$gone"])),
        "Tuesday 14 November 2023\n\
         [22:13] Bob: hello\n\
         [22:13] Bob: two\nlines\n\
         \n\
         Wednesday 15 November 2023\n\
         [22:13] Bob: next day\n"
    );
    assert_eq!(chat_log(&rows(&items), &[]), "");
}
