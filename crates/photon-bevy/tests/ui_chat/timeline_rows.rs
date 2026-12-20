#![allow(
    unused_imports,
    reason = "each module takes what it needs from the shared set"
)]
use crate::basics::*;
use crate::composer::*;
use crate::focus::*;
use crate::older_history::*;
use crate::read_receipts::*;
use crate::shortcuts::*;
use crate::sign_in_form::*;
use crate::sso::*;
use crate::support::*;
use crate::threads::*;
use crate::timeline_sending::*;

// ---- the timeline panel's rows ----------------------------------------------------------

#[test]
pub fn rows_read_sender_time_and_body_and_skip_markers() {
    let mut items = vec![
        TimelineItem {
            id: "d".to_owned(),
            body: ItemBody::DateDivider {
                timestamp_ms: 1_700_000_000_000,
            },
        },
        message("1", "alice", "hello"),
    ];
    let mut mine = message("2", "bob", "sending this");
    if let ItemBody::Event(event) = &mut mine.body {
        event.sender.display_name = None;
        event.send_state = Some(SendState::Sending);
    }
    items.push(mine);
    items.push(TimelineItem {
        id: "r".to_owned(),
        body: ItemBody::ReadMarker,
    });

    let rows = timeline::rows(&items);

    assert_eq!(rows.len(), 2);
    assert_eq!(
        (
            rows[0].sender.as_str(),
            rows[0].time.as_str(),
            rows[0].body.as_str()
        ),
        ("alice", "22:13", "hello")
    );
    assert_eq!(rows[0].status, None);
    assert_eq!(rows[1].sender, "@bob:example.org");
    assert_eq!(rows[1].status, Some("sending"));
}

#[test]
pub fn rows_carry_the_senders_picture() {
    let mut pictured = message("1", "alice", "hi");
    if let ItemBody::Event(event) = &mut pictured.body {
        event.sender.avatar = Some(Media::plain("mxc://example.org/alice"));
    }
    let plain = message("2", "bob", "yo");

    let avatars: Vec<_> = timeline::rows(&[pictured, plain])
        .into_iter()
        .map(|row| row.avatar)
        .collect();

    assert_eq!(
        avatars,
        [Some(Media::plain("mxc://example.org/alice")), None]
    );
}

#[test]
pub fn rows_leave_out_call_membership_changes() {
    let mut joined = message("1", "alice", "x");
    let mut legacy = message("2", "bob", "x");
    if let ItemBody::Event(event) = &mut joined.body {
        event.content = ItemContent::Unsupported {
            event_type: "org.matrix.msc3401.call.member".to_owned(),
        };
    }
    if let ItemBody::Event(event) = &mut legacy.body {
        event.content = ItemContent::Unsupported {
            event_type: "m.call.member".to_owned(),
        };
    }
    let said = message("3", "alice", "hello");

    let bodies: Vec<_> = timeline::rows(&[joined, said, legacy])
        .into_iter()
        .map(|row| row.body)
        .collect();

    assert_eq!(bodies, ["hello"]);
}

#[test]
pub fn rows_show_placeholders_for_what_cannot_be_read() {
    let mut utd = message("1", "alice", "x");
    let mut deleted = message("2", "alice", "x");
    let mut sticker = message("3", "alice", "x");
    let mut emote = message("4", "alice", "waves");
    for (item, content, decryption) in [
        (
            &mut utd,
            ItemContent::Unsupported {
                event_type: "m.room.encrypted".to_owned(),
            },
            Some(elementium_client::UtdReason::MissingKey),
        ),
        (
            &mut deleted,
            ItemContent::Unsupported {
                event_type: "redacted".to_owned(),
            },
            None,
        ),
        (
            &mut sticker,
            ItemContent::Unsupported {
                event_type: "m.sticker".to_owned(),
            },
            None,
        ),
        (
            &mut emote,
            ItemContent::Emote {
                body: "waves".to_owned(),
            },
            None,
        ),
    ] {
        if let ItemBody::Event(event) = &mut item.body {
            event.content = content;
            if let Some(reason) = decryption {
                event.decryption = Decryption::UnableToDecrypt { reason };
            }
        }
    }

    let bodies: Vec<_> = timeline::rows(&[utd, deleted, sticker, emote])
        .into_iter()
        .map(|row| row.body)
        .collect();

    assert_eq!(
        bodies,
        [
            "Unable to decrypt this message.",
            "Message deleted.",
            "alice sent a sticker",
            "* alice waves"
        ]
    );
}

#[test]
pub fn times_are_hours_and_minutes_in_utc() {
    assert_eq!(timeline::format_time(0), "00:00");
    assert_eq!(timeline::format_time(1_700_000_000_000), "22:13");
    assert_eq!(timeline::format_time(86_399_999), "23:59");
    assert_eq!(timeline::format_time(86_400_000), "00:00");
}

#[test]
pub fn messages_in_a_row_from_one_sender_share_one_header() {
    let said = |sender: &str| timeline::TimelineRow {
        avatar: None,
        id: String::new(),
        sender: sender.to_owned(),
        sender_id: None,
        time: "12:00".to_owned(),
        body: "hello".to_owned(),
        status: None,
        day: None,
        thread: None,
        event_id: None,
        quote: None,
        reactions: Vec::new(),
        edited: false,
        editable: false,
        deletable: false,
        attachment: None,
        kind: timeline::RowKind::Message,
        mentions_me: false,
        first_unread: false,
        links: Vec::new(),
    };
    let (ada, ada_again, grace) = (said("Ada"), said("Ada"), said("Grace"));
    assert!(timeline::starts_group(None, &ada));
    assert!(!timeline::starts_group(Some(&ada), &ada_again));
    assert!(timeline::starts_group(Some(&ada_again), &grace));
    let ada_next_day = timeline::TimelineRow {
        day: Some("Wednesday 15 November 2023".to_owned()),
        ..said("Ada")
    };
    assert!(timeline::starts_group(Some(&ada), &ada_next_day));
}

#[test]
pub fn days_read_as_weekday_date_month_and_year_in_utc() {
    assert_eq!(timeline::format_day(0), "Thursday 1 January 1970");
    assert_eq!(
        timeline::format_day(1_700_000_000_000),
        "Tuesday 14 November 2023"
    );
    assert_eq!(
        timeline::format_day(951_782_400_000),
        "Tuesday 29 February 2000"
    );
    assert_eq!(
        timeline::format_day(951_868_799_999),
        "Tuesday 29 February 2000"
    );
    assert_eq!(
        timeline::format_day(951_868_800_000),
        "Wednesday 1 March 2000"
    );
    assert_eq!(
        timeline::format_day(1_704_067_199_999),
        "Sunday 31 December 2023"
    );
}

#[test]
pub fn a_date_divider_names_the_day_on_the_next_message_only() {
    let items = [
        TimelineItem {
            id: "d".to_owned(),
            body: ItemBody::DateDivider {
                timestamp_ms: 1_700_000_000_000,
            },
        },
        message("1", "alice", "hello"),
        message("2", "alice", "again"),
    ];

    let days: Vec<_> = timeline::rows(&items)
        .into_iter()
        .map(|row| row.day)
        .collect();

    assert_eq!(days, [Some("Tuesday 14 November 2023".to_owned()), None]);
}

#[test]
pub fn the_view_says_what_is_going_on_when_there_are_no_rows() {
    let rooms: [photon_api::rooms::RoomRow; 0] = [];
    let timeline_state = TimelineState::default();

    let idle = timeline::view_model(
        &RoomOpenState::Idle,
        &timeline_state,
        &rooms,
        &ThreadState::default(),
    );
    assert_eq!(idle.notice.as_deref(), Some("Choose a room to read it."));

    let opening = timeline::view_model(
        &RoomOpenState::Opening {
            room_id: "!a:example.org".to_owned(),
        },
        &timeline_state,
        &rooms,
        &ThreadState::default(),
    );
    assert_eq!(opening.notice.as_deref(), Some("Loading messages..."));
    assert_eq!(opening.title, "!a:example.org");

    let empty = timeline::view_model(
        &RoomOpenState::Open(photon_bevy::client_port::OpenedRoom {
            room_id: "!a:example.org".to_owned(),
        }),
        &timeline_state,
        &rooms,
        &ThreadState::default(),
    );
    assert_eq!(empty.notice.as_deref(), Some("No messages yet."));
}

#[test]
pub fn the_view_follows_the_open_room_and_its_name() {
    let mut app = signed_in_app(&chatty());

    open(&mut app, "!a:example.org");
    app.update();

    let view = app.world().resource::<TimelineView>();
    assert_eq!(view.title, "General");
    assert_eq!(view.notice, None);
    let shown: Vec<_> = view.rows.iter().map(|row| row.body.as_str()).collect();
    assert_eq!(shown, ["hello", "hi"]);
}
