//! Runs of room notices, and of deleted messages, folded under one summary line: the core finds the runs and words
//! them, and a GUI only keeps which ones the person opened. Pure functions, no port and no GUI.
#![allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use std::collections::HashSet;

use photon_client::{
    CallIntent, Decryption, EventItem, EventRef, ItemBody, ItemContent, MemberChange, RoomChange,
    SendState, Sender, TimelineItem,
};
use photon_api::timeline::{Folded, TimelineRow, folded};
use photon_core::present::{folds, rows};

const TIME: u64 = 1_700_000_000_000;

fn event(id: &str, from: &str, content: ItemContent) -> TimelineItem {
    TimelineItem {
        id: id.to_owned(),
        body: ItemBody::Event(Box::new(EventItem {
            event_ref: EventRef::Remote {
                event_id: format!("${id}"),
            },
            sender: Sender {
                avatar: None,
                user_id: format!("@{from}:example.org"),
                display_name: Some(from.to_owned()),
            },
            timestamp_ms: TIME,
            content,
            decryption: Decryption::Plain,
            send_state: Some(SendState::Sent),
            thread_root: None,
            thread_replies: 0,
            in_reply_to: None,
            reactions: Vec::new(),
            edited: false,
            highlighted: false,
            formatted: None,
            readers: Vec::new(),
            mentions: Vec::new(),
        })),
    }
}

fn text(id: &str, from: &str, body: &str) -> TimelineItem {
    event(
        id,
        from,
        ItemContent::Text {
            body: body.to_owned(),
        },
    )
}

fn member(id: &str, actor: &str, whose: &str, change: MemberChange) -> TimelineItem {
    event(
        id,
        actor,
        ItemContent::Member {
            user_id: format!("@{whose}:example.org"),
            name: Some(whose.to_owned()),
            change,
        },
    )
}

fn room(id: &str, from: &str, change: RoomChange) -> TimelineItem {
    event(id, from, ItemContent::Room { change })
}

fn call(id: &str, from: &str) -> TimelineItem {
    event(
        id,
        from,
        ItemContent::call_notice(CallIntent::Video),
    )
}

/// The rows as a GUI lists them with `open` folds opened.
fn shown(rows: &[TimelineRow], open: &HashSet<&str>) -> Vec<String> {
    let folds = folds(rows);
    folded(rows, |row| &row.id, &folds, |key| open.contains(key))
        .iter()
        .map(|entry| match entry {
            Folded::Row(row) => row.id.to_string(),
            Folded::Fold { fold, open } => format!("fold({}, open={open})", fold.summary),
        })
        .collect()
}

fn closed(rows: &[TimelineRow]) -> Vec<String> {
    shown(rows, &HashSet::new())
}

fn run(count: usize) -> Vec<TimelineRow> {
    let names = ["Lace", "rodji", "Jana", "icelyn", "Ali"];
    let mut items = vec![text("m0", "Alison", "hello")];
    for index in 0..count {
        let name = names[index % names.len()];
        items.push(member(
            &format!("s{index}"),
            name,
            name,
            MemberChange::Joined,
        ));
    }
    items.push(text("m1", "Alison", "bye"));
    rows(&items)
}

#[test]
fn a_short_run_of_membership_changes_shows_every_line() {
    assert_eq!(closed(&run(2)), ["m0", "s0", "s1", "m1"]);
}

#[test]
fn a_long_run_of_membership_changes_folds_into_one_summary() {
    assert_eq!(
        closed(&run(4)),
        [
            "m0",
            "fold(Lace joined, rodji joined and 2 more, open=false)",
            "m1"
        ]
    );
}

#[test]
fn an_opened_fold_shows_its_lines_under_the_summary() {
    assert_eq!(
        shown(&run(3), &["s0"].into()),
        [
            "m0",
            "fold(Lace joined, rodji joined and 1 more, open=true)",
            "s0",
            "s1",
            "s2",
            "m1"
        ]
    );
}

#[test]
fn a_new_day_splits_a_run() {
    let mut rows = run(4);
    rows[3].day = Some("Monday 1 January 2024".into());

    assert_eq!(closed(&rows), ["m0", "s0", "s1", "s2", "s3", "m1"]);
}

#[test]
fn call_notices_are_not_folded_with_membership_changes() {
    let mut items = vec![call("c", "Alison")];
    for index in 0..3 {
        items.push(member(
            &format!("s{index}"),
            "Lace",
            "Lace",
            MemberChange::Joined,
        ));
    }
    let shown = closed(&rows(&items));

    assert_eq!(shown[0], "c");
    assert!(shown[1].starts_with("fold("), "{shown:?}");
}

#[test]
fn a_room_created_and_configured_by_one_person_folds_into_one_line() {
    let rows = rows(&[
        room("1", "Alison", RoomChange::Created { from: None }),
        member("2", "Alison", "Alison", MemberChange::Joined),
        room("3", "Alison", RoomChange::PowerLevels),
        room("4", "Alison", RoomChange::Encryption),
        room("5", "Alison", RoomChange::Name(Some("Selfies".to_owned()))),
        text("6", "Alison", "hello"),
    ]);

    assert_eq!(
        closed(&rows),
        [
            "fold(Alison created and configured the room, open=false)",
            "6"
        ]
    );
}

#[test]
fn a_room_created_with_others_joining_is_summed_up_change_by_change() {
    let rows = rows(&[
        room("1", "Alison", RoomChange::Created { from: None }),
        member("2", "Lace", "Lace", MemberChange::Joined),
        member("3", "Jana", "Jana", MemberChange::Joined),
    ]);

    assert_eq!(
        closed(&rows),
        ["fold(Alison created the room, Lace joined and 1 more, open=false)"]
    );
}

#[test]
fn a_summary_says_each_change_once_and_counts_repeats() {
    let rows = rows(&[
        text("m", "Alison", "hello"),
        room("1", "Lace", RoomChange::Topic(Some("pics".to_owned()))),
        room("2", "Lace", RoomChange::PowerLevels),
        room("3", "Lace", RoomChange::PowerLevels),
        room("4", "Lace", RoomChange::PowerLevels),
    ]);

    assert_eq!(
        closed(&rows),
        [
            "m",
            "fold(Lace changed the topic to \"pics\", Lace changed the permissions (3 times), open=false)"
        ]
    );
}

#[test]
fn a_summary_of_many_different_changes_names_two_and_counts_the_rest() {
    let rows = rows(&[
        room("1", "Lace", RoomChange::PowerLevels),
        room("2", "Lace", RoomChange::PowerLevels),
        member("3", "Jana", "Jana", MemberChange::Joined),
        member("4", "rodji", "rodji", MemberChange::Joined),
    ]);

    assert_eq!(
        closed(&rows),
        ["fold(Lace changed the permissions (2 times), Jana joined and 1 more, open=false)"]
    );
}

#[test]
fn each_fold_names_its_first_row_and_how_many_it_holds() {
    let found = folds(&run(4));

    assert_eq!(found.len(), 1);
    assert_eq!((&*found[0].first, found[0].len), ("s0", 4));
}

#[test]
fn an_upgraded_rooms_notice_links_to_the_new_room_and_stands_out_of_a_run() {
    let mut items: Vec<_> = (0..3)
        .map(|n| room(&format!("s{n}"), "Lace", RoomChange::PowerLevels))
        .collect();
    let to = Some("!new:example.org".to_owned());
    items.push(room("up", "Alison", RoomChange::Upgraded { to }));
    let rows = rows(&items);

    let shown = closed(&rows);
    assert!(shown[0].starts_with("fold("), "{shown:?}");
    assert_eq!(shown[1], "up", "the notice was folded away");

    let notice = &rows[3];
    assert_eq!(
        &*notice.body,
        "Alison upgraded this room. Open the new room"
    );
    let link = &notice.links[0];
    assert_eq!(
        notice.body.get(link.start..link.end),
        Some("Open the new room")
    );
    let to = photon_core::links::classify(&link.href);
    let new = photon_core::links::RoomRef::Id("!new:example.org".to_owned());
    assert!(
        matches!(to, Some(photon_core::links::LinkTarget::Room { room, .. }) if room == new),
        "the link goes elsewhere"
    );
}

#[test]
fn a_room_that_replaced_another_starts_with_a_link_to_the_older_messages() {
    let from = Some("!old:example.org".to_owned());
    let rows = rows(&[room("made", "Alison", RoomChange::Created { from })]);
    let notice = &rows[0];
    assert_eq!(&*notice.body, "Alison created the room. See older messages");
    let link = &notice.links[0];
    assert_eq!(
        notice.body.get(link.start..link.end),
        Some("See older messages")
    );
    let to = photon_core::links::classify(&link.href);
    let old = photon_core::links::RoomRef::Id("!old:example.org".to_owned());
    assert!(
        matches!(to, Some(photon_core::links::LinkTarget::Room { room, .. }) if room == old),
        "the link goes elsewhere"
    );
}

fn deleted(id: &str, from: &str) -> TimelineItem {
    event(
        id,
        from,
        ItemContent::Unsupported {
            event_type: "redacted".to_owned(),
        },
    )
}

#[test]
fn a_run_of_deleted_messages_folds_and_says_whose_they_were() {
    let theirs = rows(&[
        text("m0", "Alison", "hello"),
        deleted("d0", "spam"),
        deleted("d1", "spam"),
        deleted("d2", "spam"),
        text("m1", "Alison", "bye"),
    ]);
    assert_eq!(
        closed(&theirs),
        ["m0", "fold(3 messages from spam were deleted, open=false)", "m1"]
    );
    let mixed = rows(&[
        deleted("d0", "spam"),
        deleted("d1", "Lace"),
        deleted("d2", "spam"),
    ]);
    assert_eq!(closed(&mixed), ["fold(3 messages were deleted, open=false)"]);
}

#[test]
fn deleted_messages_and_room_notices_fold_apart() {
    let mut items: Vec<_> = (0..3).map(|at| deleted(&format!("d{at}"), "spam")).collect();
    items.extend((0..3).map(|at| {
        member(&format!("s{at}"), "Lace", "Lace", MemberChange::Joined)
    }));
    assert_eq!(
        closed(&rows(&items)),
        [
            "fold(3 messages from spam were deleted, open=false)",
            "fold(Lace joined (3 times), open=false)"
        ]
    );
}

#[test]
fn a_deleted_message_with_a_thread_stays_in_sight() {
    let mut root = deleted("d1", "spam");
    if let ItemBody::Event(event) = &mut root.body {
        event.thread_replies = 2;
    }
    let shown = rows(&[
        deleted("d0", "spam"),
        root,
        deleted("d2", "spam"),
        deleted("d3", "spam"),
    ]);
    assert_eq!(closed(&shown), ["d0", "d1", "d2", "d3"]);
}
