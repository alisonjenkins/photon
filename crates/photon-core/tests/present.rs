//! What a timeline row says: formatted time and day, who sent it, what is shown for the
//! events a GUI should not draw. Pure functions, no port and no GUI.
#![allow(clippy::expect_used, clippy::indexing_slicing)]

use elementium_client::{
    CallIntent, Decryption, EventItem, EventRef, ItemBody, ItemContent, MemberChange, Reaction,
    ReplyQuote, SendState, Sender, TimelineItem,
};
use photon_api::timeline::{ReactionChip, RowKind, SendStatus};
use photon_core::present::{RowCache, format_day, format_time, rows, rows_for, rows_reusing};

/// 2023-11-14T22:13:20Z, a Tuesday.
const TIME: u64 = 1_700_000_000_000;

fn event(id: &str, from: &str, content: ItemContent) -> EventItem {
    EventItem {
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
        send_state: None,
        thread_root: None,
        thread_replies: 0,
        in_reply_to: None,
        reactions: Vec::new(),
        edited: false,
        highlighted: false,
    }
}

fn item(id: &str, event: EventItem) -> TimelineItem {
    TimelineItem {
        id: id.to_owned(),
        body: ItemBody::Event(Box::new(event)),
    }
}

fn text(id: &str, from: &str, body: &str) -> EventItem {
    event(
        id,
        from,
        ItemContent::Text {
            body: body.to_owned(),
        },
    )
}

#[test]
fn a_time_is_hours_and_minutes_in_utc() {
    assert_eq!(format_time(TIME), "22:13");
    assert_eq!(format_time(0), "00:00");
    assert_eq!(format_time(86_399_000), "23:59");
}

#[test]
fn a_day_names_the_weekday_date_and_year_in_utc() {
    assert_eq!(format_day(TIME), "Tuesday 14 November 2023");
    assert_eq!(format_day(0), "Thursday 1 January 1970");
    assert_eq!(format_day(951_782_400_000), "Tuesday 29 February 2000");
}

#[test]
fn a_day_is_right_across_month_and_century_boundaries() {
    assert_eq!(format_day(1_678_838_400_000), "Wednesday 15 March 2023");
    assert_eq!(format_day(951_868_800_000), "Wednesday 1 March 2000");
    assert_eq!(format_day(946_598_400_000), "Friday 31 December 1999");
    assert_eq!(format_day(1_703_980_800_000), "Sunday 31 December 2023");
    assert_eq!(format_day(1_704_067_200_000), "Monday 1 January 2024");
    assert_eq!(format_day(4_107_542_400_000), "Monday 1 March 2100");
}

#[test]
fn a_message_row_has_the_formatted_time_and_the_sender_name() {
    let rows = rows(&[item("a", text("a", "alice", "hello"))]);
    assert_eq!(rows.len(), 1);
    assert_eq!(&*rows[0].body, "hello");
    assert_eq!(&*rows[0].sender, "alice");
    assert_eq!(&*rows[0].time, "22:13");
    assert_eq!(rows[0].kind, RowKind::Message);
    assert_eq!(
        rows[0].event_id.as_ref().map(photon_api::EventId::as_str),
        Some("$a")
    );
}

#[test]
fn a_sender_without_a_display_name_is_shown_by_user_id() {
    let mut nameless = text("a", "alice", "hi");
    nameless.sender.display_name = None;
    let rows = rows(&[item("a", nameless)]);
    assert_eq!(&*rows[0].sender, "@alice:example.org");
}

#[test]
fn a_date_divider_names_the_day_on_the_row_after_it() {
    let items = vec![
        TimelineItem {
            id: "d".to_owned(),
            body: ItemBody::DateDivider { timestamp_ms: TIME },
        },
        item("a", text("a", "alice", "one")),
        item("b", text("b", "alice", "two")),
    ];
    let rows = rows(&items);
    assert_eq!(rows[0].day.as_deref(), Some("Tuesday 14 November 2023"));
    assert_eq!(rows[1].day, None);
}

#[test]
fn only_the_users_own_delivered_messages_can_be_deleted() {
    let mut own = text("a", "alice", "mine");
    own.send_state = Some(SendState::Sent);
    let theirs = text("b", "bob", "theirs");
    let mut echo = text("c", "alice", "sending");
    echo.event_ref = EventRef::LocalEcho {
        transaction_id: "t".to_owned(),
    };
    echo.send_state = Some(SendState::Sending);
    let rows = rows(&[item("a", own), item("b", theirs), item("c", echo)]);
    assert!(rows[0].redact.is_some() && rows[0].editable);
    assert!(rows[1].redact.is_none() && !rows[1].editable);
    assert!(rows[2].redact.is_none());
    assert_eq!(rows[2].status, Some(SendStatus::Sending));
    assert_eq!(rows[2].event_id, None);
}

#[test]
fn a_failed_send_says_not_sent() {
    let mut failed = text("a", "alice", "x");
    failed.send_state = Some(SendState::Failed {
        error: "offline".to_owned(),
    });
    let rows = rows(&[item("a", failed)]);
    assert_eq!(rows[0].status.map(SendStatus::label), Some("not sent"));
}

#[test]
fn reactions_and_threads_are_worded_for_reading() {
    let mut root = text("a", "alice", "root");
    root.thread_replies = 2;
    root.reactions = vec![Reaction {
        key: "+1".to_owned(),
        count: 2,
        mine: true,
    }];
    let mut single = text("b", "alice", "other");
    single.thread_replies = 1;
    let rows = rows(&[item("a", root), item("b", single)]);
    assert_eq!(
        rows[0].thread.as_ref().map(|t| &*t.label),
        Some("2 replies")
    );
    assert_eq!(rows[1].thread.as_ref().map(|t| &*t.label), Some("1 reply"));
    assert_eq!(
        rows[0].reactions.as_ref(),
        [ReactionChip {
            key: "+1".into(),
            label: "+1 2".into(),
            mine: true
        }]
    );
}

#[test]
fn a_reply_quotes_the_message_it_answers() {
    let mut reply = text("b", "bob", "yes");
    reply.in_reply_to = Some(ReplyQuote {
        event_id: "$a".to_owned(),
        quoted: None,
    });
    let rows = rows(&[item("b", reply)]);
    assert_eq!(
        rows[0].quote.as_deref(),
        Some("A message that is not loaded")
    );
}

#[test]
fn an_unreadable_message_says_so_and_cannot_be_deleted() {
    let mut locked = text("a", "bob", "ciphertext");
    locked.send_state = Some(SendState::Sent);
    locked.decryption = Decryption::UnableToDecrypt {
        reason: elementium_client::UtdReason::MissingKey,
    };
    let rows = rows(&[item("a", locked)]);
    assert_eq!(&*rows[0].body, "Unable to decrypt this message.");
    assert!(!rows[0].editable);
}

#[test]
fn a_call_notice_right_after_another_from_the_same_sender_is_one_call() {
    let call = |id: &str, from: &str| {
        item(
            id,
            event(
                id,
                from,
                ItemContent::CallNotice {
                    intent: CallIntent::Video,
                },
            ),
        )
    };
    let rows = rows(&[call("a", "alice"), call("b", "alice"), call("c", "bob")]);
    assert_eq!(rows.len(), 2);
    assert_eq!(&*rows[0].body, "alice started a video call");
    assert_eq!(rows[0].kind, RowKind::Call);
}

#[test]
fn membership_changes_are_state_lines_and_empty_ones_are_left_out() {
    let member = |id: &str, change: MemberChange| {
        item(
            id,
            event(
                id,
                "alice",
                ItemContent::Member {
                    user_id: "@bob:example.org".to_owned(),
                    name: Some("bob".to_owned()),
                    change,
                },
            ),
        )
    };
    let rows = rows(&[
        member("a", MemberChange::Joined),
        member("b", MemberChange::Other),
    ]);
    assert_eq!(rows.len(), 1);
    assert_eq!(&*rows[0].body, "bob joined");
    assert!(rows[0].kind.is_state());
}

#[test]
fn the_read_marker_and_start_of_room_are_not_rows() {
    let items = vec![
        TimelineItem {
            id: "s".to_owned(),
            body: ItemBody::TimelineStart,
        },
        TimelineItem {
            id: "r".to_owned(),
            body: ItemBody::ReadMarker,
        },
    ];
    assert!(rows(&items).is_empty());
}

#[test]
fn a_moderator_can_delete_other_peoples_delivered_messages_but_not_edit_them() {
    let theirs = text("b", "bob", "theirs");
    let rows = rows_for(&[item("b", theirs)], true);
    assert!(rows[0].redact.is_some());
    assert!(!rows[0].editable);
}

#[test]
fn without_the_power_other_peoples_messages_cannot_be_deleted() {
    let theirs = text("b", "bob", "theirs");
    let rows = rows_for(&[item("b", theirs)], false);
    assert!(rows[0].redact.is_none());
}

#[test]
fn own_messages_can_be_deleted_without_the_power() {
    let mut own = text("a", "alice", "mine");
    own.send_state = Some(SendState::Sent);
    let rows = rows_for(&[item("a", own)], false);
    assert!(rows[0].redact.is_some());
}

#[test]
fn a_moderator_cannot_delete_what_is_already_deleted_or_not_yet_sent_or_not_a_message() {
    let gone = event(
        "g",
        "bob",
        ItemContent::Unsupported {
            event_type: "redacted".to_owned(),
        },
    );
    let mut echo = text("e", "bob", "sending");
    echo.event_ref = EventRef::LocalEcho {
        transaction_id: "t".to_owned(),
    };
    let joined = event(
        "j",
        "bob",
        ItemContent::Member {
            user_id: "@bob:example.org".to_owned(),
            name: Some("bob".to_owned()),
            change: MemberChange::Joined,
        },
    );
    let rows = rows_for(&[item("g", gone), item("e", echo), item("j", joined)], true);
    assert!(rows.iter().all(|row| row.redact.is_none()));
}

#[test]
fn a_change_of_power_does_not_serve_the_row_built_before_it() {
    let items = [item("b", text("b", "bob", "theirs"))];
    let mut cache = RowCache::default();
    assert!(rows_reusing(&items, &mut cache)[0].redact.is_none());

    cache.set_redact_others(true);
    assert!(rows_reusing(&items, &mut cache)[0].redact.is_some());

    cache.set_redact_others(false);
    assert!(rows_reusing(&items, &mut cache)[0].redact.is_none());
}

#[test]
fn a_deleted_message_says_so_and_is_a_message_row() {
    let gone = event(
        "g",
        "bob",
        ItemContent::Unsupported {
            event_type: "redacted".to_owned(),
        },
    );
    let rows = rows(&[item("g", gone)]);
    assert_eq!(&*rows[0].body, "Message deleted.");
    assert_eq!(rows[0].kind, RowKind::Message);
}

#[test]
fn an_event_this_client_cannot_show_is_a_quiet_state_line() {
    let cases = [
        ("m.sticker", "alice sent a sticker"),
        ("m.poll.start", "alice started a poll"),
        ("m.beacon_info", "alice shared their live location"),
        ("m.call.invite", "alice called"),
        (
            "org.example.custom",
            "alice sent something Photon can't show yet",
        ),
    ];
    for (event_type, said) in cases {
        let other = event(
            "u",
            "alice",
            ItemContent::Unsupported {
                event_type: event_type.to_owned(),
            },
        );
        let rows = rows(&[item("u", other)]);
        assert_eq!(rows.len(), 1, "{event_type} is a row");
        assert_eq!(&*rows[0].body, said, "{event_type}");
        assert_eq!(rows[0].kind, RowKind::State, "{event_type}");
    }
}
