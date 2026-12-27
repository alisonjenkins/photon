//! What a timeline row says: formatted time and day, who sent it, what is shown for the
//! events a GUI should not draw. Pure functions, no port and no GUI.
#![allow(clippy::expect_used, clippy::indexing_slicing)]

use jiff::tz::TimeZone;
use std::sync::Arc;

use photon_client::{
    CallIntent, Decryption, EventItem, EventRef, ItemBody, ItemContent, Media, MemberChange,
    ListDiff, Mention, NameChange, QuotedEvent, Reaction, ReplyQuote, RoomChange, SendFailure, SendState, Sender,
    TimelineItem, Trust, TrustDoubt,
};
use photon_api::{UnsentId, UserId};
use photon_api::drafts::MentionSpan;
use photon_api::unreadable::Unlock;
use photon_api::timeline::{
    Attachment, NotSentReason, ReactionChip, RowKind, SendStatus, TrustIssue, Unsent,
};
use photon_core::local_time::Clock;
use photon_core::present::{
    RowCache, preview, rows, rows_for, rows_reusing,
};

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
        formatted: None,
        readers: Vec::new(),
        mentions: Vec::new(),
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
    assert_eq!(Clock::default().time(TIME), "22:13");
    assert_eq!(Clock::default().time(0), "00:00");
    assert_eq!(Clock::default().time(86_399_999), "23:59");
    assert_eq!(Clock::default().time(86_400_000), "00:00");
}

#[test]
fn a_day_names_the_weekday_date_and_year_in_utc() {
    assert_eq!(Clock::default().day(TIME), "Tuesday 14 November 2023");
    assert_eq!(Clock::default().day(0), "Thursday 1 January 1970");
    assert_eq!(Clock::default().day(951_782_400_000), "Tuesday 29 February 2000");
}

#[test]
fn a_day_is_right_across_month_and_century_boundaries() {
    assert_eq!(Clock::default().day(1_678_838_400_000), "Wednesday 15 March 2023");
    assert_eq!(Clock::default().day(951_868_800_000), "Wednesday 1 March 2000");
    assert_eq!(Clock::default().day(946_598_400_000), "Friday 31 December 1999");
    assert_eq!(Clock::default().day(1_703_980_800_000), "Sunday 31 December 2023");
    assert_eq!(Clock::default().day(1_704_067_200_000), "Monday 1 January 2024");
    assert_eq!(Clock::default().day(4_107_542_400_000), "Monday 1 March 2100");
}

#[test]
fn a_day_ends_at_midnight() {
    assert_eq!(
        Clock::default().day(951_868_799_999),
        "Tuesday 29 February 2000"
    );
    assert_eq!(
        Clock::default().day(1_704_067_199_999),
        "Sunday 31 December 2023"
    );
}

#[test]
fn a_time_beyond_the_calendar_is_its_last_day() {
    assert_eq!(
        Clock::default().day(u64::MAX),
        "Thursday 30 December 9999"
    );
}

/// Half an hour past midnight on 2 July 2026 in London, still 1 July in UTC.
const LATE: u64 = 1_782_948_600_000;

#[test]
fn rows_tell_the_time_and_day_where_the_reader_is() {
    let mut late = text("a", "alice", "hello");
    late.timestamp_ms = LATE;
    let items = [
        TimelineItem {
            id: "d".to_owned(),
            body: ItemBody::DateDivider { timestamp_ms: LATE },
        },
        item("a", late),
    ];
    let mut cache = RowCache::default();
    let shown = |cache: &mut RowCache| {
        let row = rows_reusing(&items, cache).remove(0);
        (row.time.to_string(), row.day.map(|day| day.to_string()))
    };
    assert_eq!(
        shown(&mut cache),
        ("23:30".to_owned(), Some("Wednesday 1 July 2026".to_owned()))
    );
    // The rows kept from the last update follow the reader to another zone.
    cache.set_clock(Clock::new(TimeZone::get("Europe/London").expect("a known zone"), false));
    assert_eq!(
        shown(&mut cache),
        ("00:30".to_owned(), Some("Thursday 2 July 2026".to_owned()))
    );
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
    assert!(rows[0].redact.is_some() && rows[0].edit.is_some());
    assert!(rows[1].redact.is_none() && rows[1].edit.is_none());
    assert!(rows[2].redact.is_none());
    assert_eq!(rows[2].status, Some(SendStatus::Sending));
    assert_eq!(rows[2].cancel, Some(UnsentId::new("t")));
    assert!(rows[0].cancel.is_none() && rows[1].cancel.is_none());
    assert_eq!(rows[2].event_id, None);
}

#[test]
fn a_failed_send_says_not_sent() {
    let mut failed = text("a", "alice", "x");
    failed.event_ref = EventRef::LocalEcho {
        transaction_id: "t1".to_owned(),
    };
    failed.send_state = Some(SendState::Failed {
        reason: SendFailure::Unreachable,
    });
    let rows = rows(&[item("a", failed)]);
    assert_eq!(
        rows[0].status,
        Some(SendStatus::NotSent(Unsent {
            message: UnsentId::new("t1"),
            reason: NotSentReason::Unreachable,
        }))
    );
}

#[test]
fn a_reaction_with_a_long_text_is_cut_on_its_chip_and_whole_in_its_key() {
    let key = format!("first{}\nsecond line", " and more".repeat(20));
    let mut message = text("a", "alice", "hello");
    message.reactions = vec![Reaction {
        key: key.clone(),
        count: 1,
        mine: false,
        others: Vec::new(),
    }];
    let rows = rows(&[item("a", message)]);
    let chip = &rows[0].reactions[0];
    assert_eq!(&*chip.key, key);
    assert!(chip.label.chars().count() < 50, "{}", chip.label);
    assert!(chip.label.ends_with("... 1"), "{}", chip.label);
    assert!(chip.who.chars().count() < 100, "{}", chip.who);
}

#[test]
fn reactions_and_threads_are_worded_for_reading() {
    let mut root = text("a", "alice", "root");
    root.thread_replies = 2;
    root.reactions = vec![Reaction {
        key: "+1".to_owned(),
        count: 2,
        mine: true,
        others: Vec::new(),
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
            mine: true,
            who: "You and 1 other reacted with +1".into(),
        }]
    );
}

#[test]
fn a_quote_says_when_the_message_may_not_be_theirs() {
    let quote = |decryption| {
        let asked = text("a", "alice", "lunch?");
        let mut reply = text("b", "bob", "yes");
        reply.in_reply_to = Some(ReplyQuote {
            event_id: "$a".to_owned(),
            quoted: Some(QuotedEvent {
                sender: asked.sender,
                content: asked.content,
                decryption,
            }),
        });
        rows(&[item("b", reply)])[0].quote.as_deref().map(str::to_owned)
    };
    let plain = quote(Decryption::Plain).expect("a quote");
    assert!(plain.ends_with(": lunch?"), "{plain}");
    let marked = |mark: &str| Some(format!("({mark}) {plain}"));
    assert_eq!(quote(Decryption::SentInClear), marked("not encrypted"));
    let trust = Trust::Doubted(TrustDoubt::WrongSender);
    assert_eq!(quote(Decryption::Decrypted { trust }), marked("perhaps not from"));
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
        reason: photon_client::UtdReason::MissingKey,
    };
    let rows = rows(&[item("a", locked)]);
    assert_eq!(
        &*rows[0].body,
        "This message can't be read yet: its key has not reached you."
    );
    assert_eq!(rows[0].acts.unlock, Some(Unlock::AskForKey));
    assert!(rows[0].edit.is_none());
}

#[test]
fn a_call_notice_right_after_another_from_the_same_sender_is_one_call() {
    let call = |id: &str, from: &str| {
        item(
            id,
            event(
                id,
                from,
                ItemContent::call_notice(CallIntent::Video),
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
    assert!(rows[0].edit.is_none());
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
fn a_poll_is_not_offered_for_forwarding_and_words_are() {
    let poll = photon_client::Poll {
        question: "Lunch?".to_owned(),
        answers: Vec::new(),
        max_choices: 1,
        disclosed: true,
        voters: 0,
        ended: false,
    };
    let forwards = |event| rows(&[item("m", event)])[0].acts.forward;
    assert!(forwards(text("m", "bob", "hi")));
    assert!(!forwards(event("m", "bob", ItemContent::Poll(poll))));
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
fn a_deleted_message_is_one_line_that_says_whose_it_was() {
    let gone = event(
        "g",
        "bob",
        ItemContent::Unsupported {
            event_type: "redacted".to_owned(),
        },
    );
    let rows = rows(&[item("g", gone)]);
    assert_eq!(&*rows[0].body, "A message from bob was deleted");
    assert_eq!(rows[0].kind, RowKind::Deleted);
}

#[test]
fn a_sticker_is_a_message_with_its_picture() {
    let wave = event(
        "s",
        "alice",
        ItemContent::Sticker {
            body: "wave".to_owned(),
            media: photon_client::Media::plain("mxc://example.org/wave"),
            moves: true,
        },
    );
    let rows = rows(&[item("s", wave)]);
    assert_eq!(rows[0].kind, RowKind::Message);
    assert_eq!(&*rows[0].body, "Sticker: wave");
    assert_eq!(
        rows[0].attachment,
        Some(photon_api::timeline::Attachment::Sticker {
            name: "wave".into(),
            key: "mxc://example.org/wave".into(),
            moves: true,
        })
    );
}

#[test]
fn an_event_this_client_cannot_show_is_a_quiet_state_line() {
    let cases = [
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

#[test]
fn a_room_change_is_a_sentence_said_of_whoever_made_it() {
    let room =
        |id: &str, change: RoomChange| item(id, event(id, "alice", ItemContent::Room { change }));
    let rows = rows(&[
        room("a", RoomChange::Name(Some("Garden".to_owned()))),
        room("b", RoomChange::Name(None)),
        room("c", RoomChange::Topic(Some("Weekend plans".to_owned()))),
        room("d", RoomChange::Topic(None)),
        room("e", RoomChange::Avatar { set: true }),
        room("f", RoomChange::Avatar { set: false }),
    ]);
    let bodies: Vec<&str> = rows.iter().map(|row| &*row.body).collect();
    assert_eq!(
        bodies,
        [
            "alice changed the room name to Garden",
            "alice removed the room name",
            "alice changed the topic to \"Weekend plans\"",
            "alice removed the topic",
            "alice changed the room picture",
            "alice removed the room picture",
        ]
    );
    assert!(rows.iter().all(|row| row.kind.is_state()));
}

#[test]
fn creating_a_room_is_its_own_row_kind() {
    let created = event(
        "c",
        "alice",
        ItemContent::Room {
            change: RoomChange::Created { from: None },
        },
    );
    let rows = rows(&[item("c", created)]);
    assert_eq!(&*rows[0].body, "alice created the room");
    assert_eq!(rows[0].kind, RowKind::Created);
}

fn profile(id: &str, name: Option<NameChange>, avatar: bool) -> TimelineItem {
    item(
        id,
        event(
            id,
            "alice",
            ItemContent::Member {
                user_id: "@bob:example.org".to_owned(),
                name: Some("bob".to_owned()),
                change: MemberChange::Profile { name, avatar },
            },
        ),
    )
}

#[test]
fn a_profile_change_says_what_it_changed_and_is_left_out_when_nothing_did() {
    let name = |old: Option<&str>, new: Option<&str>| {
        Some(NameChange {
            old: old.map(str::to_owned),
            new: new.map(str::to_owned),
        })
    };
    let rows = rows(&[
        profile("a", name(Some("bobby"), Some("bob")), false),
        profile("b", name(None, Some("bob")), true),
        profile("c", name(Some("bobby"), None), false),
        profile("d", None, true),
        profile("e", None, false),
        profile("f", name(Some(""), Some("bob")), false),
    ]);
    let bodies: Vec<&str> = rows.iter().map(|row| &*row.body).collect();
    assert_eq!(
        bodies,
        [
            "bobby changed their name to bob",
            "@bob:example.org set their name to bob and their picture",
            "bobby removed their name",
            "bob changed their picture",
            "@bob:example.org set their name to bob",
        ]
    );
}

#[test]
fn a_picture_and_a_file_carry_their_attachment_and_text_does_not() {
    let picture = event(
        "p",
        "alice",
        ItemContent::Image {
            body: "sunset.jpg".to_owned(),
            media: Media::plain("mxc://example.org/sunset"),
            width: Some(640),
            height: Some(480),
            moves: false,
        },
    );
    let file = event(
        "f",
        "alice",
        ItemContent::File {
            name: "notes.pdf".to_owned(),
            caption: None,
            size: Some(2048),
            media: Media::plain("mxc://example.org/notes"),
        },
    );
    let rows = rows(&[
        item("p", picture),
        item("f", file),
        item("t", text("t", "alice", "hi")),
    ]);
    assert_eq!(
        rows[0].attachment,
        Some(Attachment::Image {
            name: "sunset.jpg".into(),
            key: "mxc://example.org/sunset".into(),
            width: Some(640),
            height: Some(480),
            moves: false,
        })
    );
    assert_eq!(
        rows[1].attachment,
        Some(Attachment::File {
            name: "notes.pdf".into(),
            caption: None,
            size: Some(2048),
            key: "mxc://example.org/notes".into(),
        })
    );
    assert_eq!(rows[2].attachment, None);
}

#[test]
fn a_message_nobody_replied_to_has_no_thread_link() {
    let rows = rows(&[item("a", text("a", "alice", "hi"))]);
    assert!(rows[0].thread.is_none());
}

#[test]
fn a_highlighted_message_from_someone_else_mentions_me_and_mine_does_not() {
    let mut highlighted = text("h", "bob", "ping");
    highlighted.highlighted = true;
    let plain = text("p", "bob", "hello");
    let mut echo = text("e", "alice", "sending");
    echo.highlighted = true;
    echo.send_state = Some(SendState::Sending);
    let rows = rows(&[item("h", highlighted), item("p", plain), item("e", echo)]);
    assert!(rows[0].mentions_me);
    assert!(!rows[1].mentions_me);
    assert!(!rows[2].mentions_me);
}

fn user_at(user_id: &str, start: usize, end: usize) -> Mention {
    Mention {
        target: photon_client::MentionTarget::User(user_id.to_owned()),
        start,
        end,
    }
}

#[test]
fn a_message_row_carries_its_mentions_as_spans_of_the_body() {
    let mut said = text("m", "bob", "hi Ada and @room");
    said.mentions = vec![
        user_at("@ada:example.org", 3, 6),
        Mention {
            target: photon_client::MentionTarget::Room,
            start: 11,
            end: 16,
        },
    ];
    let rows = rows(&[item("m", said)]);
    assert_eq!(
        &*rows[0].mentions,
        [
            MentionSpan {
                start: 3,
                end: 6,
                target: photon_api::drafts::MentionTarget::User(UserId::new("@ada:example.org")),
            },
            MentionSpan {
                start: 11,
                end: 16,
                target: photon_api::drafts::MentionTarget::Room,
            },
        ]
    );
}

#[test]
fn an_emote_shifts_its_mentions_past_the_sender_it_starts_with() {
    let mut waved = event(
        "e",
        "bob",
        ItemContent::Emote {
            body: "waves at Ada".to_owned(),
        },
    );
    waved.mentions = vec![user_at("@ada:example.org", 9, 12)];
    let rows = rows(&[item("e", waved)]);
    let span = &rows[0].mentions[0];
    assert_eq!(rows[0].body.get(span.start..span.end), Some("Ada"));
}

#[test]
fn a_message_that_cannot_be_decrypted_draws_no_mentions() {
    let mut hidden = text("u", "bob", "hi Ada");
    hidden.mentions = vec![user_at("@ada:example.org", 3, 6)];
    hidden.decryption = Decryption::UnableToDecrypt {
        reason: photon_client::UtdReason::MissingKey,
    };
    let rows = rows(&[item("u", hidden)]);
    assert!(rows[0].mentions.is_empty());
}

#[test]
fn call_membership_and_room_settings_nobody_reads_are_not_rows() {
    let hidden = [
        "org.matrix.msc3401.call.member",
        "m.call.member",
        "org.matrix.msc4143.rtc.member",
        "m.rtc.member",
    ]
    .into_iter()
    .enumerate()
    .map(|(n, event_type)| {
        let id = format!("h{n}");
        item(
            &id,
            event(
                &id,
                "alice",
                ItemContent::Unsupported {
                    event_type: event_type.to_owned(),
                },
            ),
        )
    });
    let settings = item(
        "s",
        event(
            "s",
            "alice",
            ItemContent::Room {
                change: RoomChange::Other {
                    event_type: "org.example.settings".to_owned(),
                },
            },
        ),
    );
    let mut items: Vec<TimelineItem> = hidden.collect();
    items.push(settings);
    items.push(item("t", text("t", "alice", "hello")));
    let rows = rows(&items);
    assert_eq!(rows.len(), 1);
    assert_eq!(&*rows[0].body, "hello");
}

const TWO_MINUTES_MS: u64 = 120_000;

fn call(id: &str, from: &str, at_ms: u64) -> TimelineItem {
    let mut notice = event(
        id,
        from,
        ItemContent::call_notice(CallIntent::Video),
    );
    notice.timestamp_ms = at_ms;
    item(id, notice)
}

#[test]
fn calls_from_one_sender_merge_up_to_two_minutes_apart() {
    let at = |ms: u64| {
        rows(&[
            call("a", "alice", TIME),
            call("b", "alice", TIME.saturating_add(ms)),
        ])
    };
    assert_eq!(at(90_000).len(), 1);
    assert_eq!(at(TWO_MINUTES_MS).len(), 1);
    assert_eq!(at(TWO_MINUTES_MS.saturating_add(1)).len(), 2);
}

#[test]
fn a_call_from_someone_else_is_a_row_of_its_own() {
    let rows = rows(&[call("a", "alice", TIME), call("b", "bob", TIME)]);
    assert_eq!(rows.len(), 2);
    assert_eq!(&*rows[1].sender, "bob");
}

#[test]
fn a_message_between_two_calls_from_one_sender_keeps_them_apart() {
    let rows = rows(&[
        call("a", "alice", TIME),
        item("m", text("m", "bob", "hi")),
        call("c", "alice", TIME),
    ]);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].kind, RowKind::Call);
}

#[test]
fn a_state_line_after_a_date_divider_keeps_a_later_call_apart() {
    let join = item(
        "j",
        event(
            "j",
            "bob",
            ItemContent::Member {
                user_id: "@bob:example.org".to_owned(),
                name: Some("bob".to_owned()),
                change: MemberChange::Joined,
            },
        ),
    );
    let rows = rows(&[
        call("a", "alice", TIME),
        TimelineItem {
            id: "d".to_owned(),
            body: ItemBody::DateDivider { timestamp_ms: TIME },
        },
        join,
        call("c", "alice", TIME),
    ]);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].kind, RowKind::Call);
}

#[test]
fn a_preview_is_cut_only_when_it_is_longer_than_the_limit() {
    assert_eq!(preview("abcde", 5), "abcde");
    assert_eq!(preview("abcdef", 5), "abcde...");
    assert_eq!(preview("first line\nsecond line", 80), "first line...");
}

#[test]
fn a_cache_remembers_whether_others_messages_may_be_deleted() {
    let mut cache = RowCache::default();
    assert!(!cache.redact_others());
    cache.set_redact_others(true);
    assert!(cache.redact_others());
}

#[test]
fn only_what_people_wrote_holds_links() {
    let topic = RoomChange::Topic(Some("see https://a.org".to_owned()));
    let rows = rows(&[
        item("a", text("a", "alice", "see https://a.org")),
        item("b", event("b", "alice", ItemContent::Room { change: topic })),
    ]);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].links.len(), 1, "a message's link is found");
    assert!(rows[1].links.is_empty(), "a notice's text is not linked");
    assert!(rows[1].body.contains("https://a.org"), "the topic is quoted");
}

/// A message from Alice with this HTML beside its plain `body`.
fn html(id: &str, body: &str, html: &str) -> TimelineItem {
    let mut event = event(
        id,
        "alice",
        ItemContent::Text {
            body: body.to_owned(),
        },
    );
    event.formatted = Some(html.to_owned());
    item(id, event)
}

#[test]
fn a_formatted_message_keeps_its_plain_body_beside_the_formatting() {
    let rows = rows(&[html("a", "do *this*", "do <em>this</em>")]);
    assert_eq!(&*rows[0].body, "do *this*");
    let formatted = rows[0].formatted.as_ref().expect("the formatting");
    let mut italic = Vec::new();
    formatted.for_each_run(&mut |run| {
        if run.style.italic {
            italic.push(run.text.to_string());
        }
    });
    assert_eq!(italic, ["this"]);
}

#[test]
fn html_that_adds_nothing_leaves_the_plain_row() {
    let rows = rows(&[html("a", "hello", "hello")]);
    assert_eq!(rows[0].formatted, None);
}

/// What the row of `event` says about where it came from.
fn trust_of(event: EventItem) -> Option<TrustIssue> {
    rows(&[item("a", event)])[0].trust
}

fn doubted(doubt: TrustDoubt) -> EventItem {
    EventItem {
        decryption: Decryption::Decrypted {
            trust: Trust::Doubted(doubt),
        },
        ..text("a", "alice", "hello")
    }
}

#[test]
fn a_message_from_a_device_in_doubt_says_which_doubt() {
    for (doubt, issue) in [
        (TrustDoubt::KeySource, TrustIssue::KeySource),
        (TrustDoubt::UnknownDevice, TrustIssue::UnknownDevice),
        (TrustDoubt::UnsignedDevice, TrustIssue::UnsignedDevice),
        (TrustDoubt::UnverifiedSender, TrustIssue::UnverifiedSender),
        (TrustDoubt::IdentityChanged, TrustIssue::IdentityChanged),
        (TrustDoubt::WrongSender, TrustIssue::WrongSender),
    ] {
        assert_eq!(trust_of(doubted(doubt)), Some(issue));
    }
}

#[test]
fn a_message_sent_in_clear_says_so_and_a_trusted_or_plain_one_says_nothing() {
    let with = |decryption| EventItem {
        decryption,
        ..text("a", "alice", "hello")
    };
    assert_eq!(
        trust_of(with(Decryption::SentInClear)),
        Some(TrustIssue::NotEncrypted)
    );
    assert_eq!(trust_of(with(Decryption::Plain)), None);
    let trust = Trust::Trusted;
    assert_eq!(trust_of(with(Decryption::Decrypted { trust })), None);
}

#[test]
fn a_notice_and_a_deleted_message_carry_no_doubt() {
    let content = |content| EventItem {
        decryption: Decryption::SentInClear,
        ..event("a", "alice", content)
    };
    let renamed = ItemContent::Room {
        change: RoomChange::Name(Some("Tea".to_owned())),
    };
    let deleted = ItemContent::Unsupported {
        event_type: "redacted".to_owned(),
    };
    assert_eq!(trust_of(content(renamed)), None);
    assert_eq!(trust_of(content(deleted)), None);
}

#[test]
fn rows_follow_every_kind_of_change_to_the_items() {
    let said = |id: &str, body: &str| item(id, text(id, "alice", body));
    let changes = vec![
        ListDiff::Append { values: vec![said("b", "b"), said("c", "c"), said("d", "d")] },
        ListDiff::PushFront { value: said("a", "a") },
        ListDiff::PushBack { value: said("e", "e") },
        ListDiff::Set { index: 1, value: said("b", "b, edited") },
        // The same message comes in elsewhere, with another text.
        ListDiff::Remove { index: 2 },
        ListDiff::Insert { index: 0, value: said("c", "c, again") },
        ListDiff::PopFront,
        ListDiff::PushFront { value: said("c", "c, a third time") },
        ListDiff::PopBack,
        ListDiff::PushBack { value: said("e", "e, again") },
        ListDiff::Truncate { length: 3 },
        ListDiff::Append { values: vec![said("d", "d, again"), said("e", "e, a third time")] },
        ListDiff::Reset { values: vec![said("a", "a"), said("b", "b, reset"), said("f", "f")] },
        ListDiff::Clear,
        ListDiff::PushBack { value: said("a", "a, after all") },
    ];
    let mut cache = RowCache::default();
    let mut items = Vec::new();
    for (step, change) in changes.into_iter().enumerate() {
        cache.apply(&mut items, vec![change]).expect("the change fits");
        assert!(rows_reusing(&items, &mut cache) == rows(&items), "stale rows after change {step}");
    }
}

#[test]
fn a_message_that_comes_again_as_it_was_keeps_its_text() {
    let said = |id: &str, body: &str| item(id, text(id, "alice", body));
    let mut cache = RowCache::default();
    let mut items = Vec::new();
    let mut shown = |change| {
        cache.apply(&mut items, vec![change]).expect("the change fits");
        rows_reusing(&items, &mut cache)
    };
    let first = shown(ListDiff::Append { values: vec![said("a", "a"), said("b", "b")] });
    let set = shown(ListDiff::Set { index: 0, value: said("a", "a") });
    let reset = shown(ListDiff::Reset { values: vec![said("z", "z"), said("a", "a"), said("b", "B")] });
    assert!(Arc::ptr_eq(&first[0].body, &set[0].body));
    assert!(Arc::ptr_eq(&first[0].body, &reset[1].body));
    assert_eq!(&*reset[2].body, "B");
}
