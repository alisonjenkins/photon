//! Call notifications and membership changes in the timeline: one compact line each, repeats
//! collapsed. Folding lives in photon-core (`tests/notice_folds.rs`). Pure view-model tests,
//! no Bevy app.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use photon_bevy::ui::timeline::{self, RowKind};
use photon_client::{
    CallIntent, Decryption, EventItem, EventRef, HistoryVisibility, ItemBody, ItemContent,
    JoinRule, MemberChange, NameChange, RoomChange, SendState, Sender, TimelineItem,
};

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

fn call(id: &str, from: &str, intent: CallIntent) -> TimelineItem {
    event(id, from, ItemContent::call_notice(intent))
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

fn shown(items: &[TimelineItem]) -> Vec<(RowKind, String)> {
    timeline::rows(items)
        .into_iter()
        .map(|row| (row.kind, row.body))
        .collect()
}

#[test]
fn a_call_notification_says_who_started_which_call() {
    let rows = shown(&[
        call("1", "Alison", CallIntent::Video),
        text("2", "Lace", "hi"),
        call("3", "Lace", CallIntent::Audio),
        text("4", "Alison", "hi"),
        call("5", "Jana", CallIntent::Unspecified),
    ]);

    assert_eq!(
        rows,
        [
            (RowKind::Call, "Alison started a video call".to_owned()),
            (RowKind::Message, "hi".to_owned()),
            (RowKind::Call, "Lace started a voice call".to_owned()),
            (RowKind::Message, "hi".to_owned()),
            (RowKind::Call, "Jana started a call".to_owned()),
        ]
    );
}

#[test]
fn repeated_call_notifications_from_one_person_show_once() {
    // Element Call sends m.rtc.notification and the legacy m.call.notify together, and a
    // rejoin sends another; with nothing said between them they are one call to the reader.
    let mut membership = text("2", "Alison", "x");
    if let ItemBody::Event(event) = &mut membership.body {
        event.content = ItemContent::Unsupported {
            event_type: "org.matrix.msc3401.call.member".to_owned(),
        };
    }
    let rows = timeline::rows(&[
        call("1", "Alison", CallIntent::Video),
        membership,
        call("3", "Alison", CallIntent::Unspecified),
        call("4", "Lace", CallIntent::Video),
    ]);

    let bodies: Vec<_> = rows.iter().map(|row| row.body.as_str()).collect();
    assert_eq!(
        bodies,
        ["Alison started a video call", "Lace started a video call"]
    );
    // The row kept is the first, so it says when the call started.
    assert_eq!(rows[0].id, "1");
}

#[test]
fn a_call_notification_after_a_message_is_its_own_row() {
    let rows = shown(&[
        call("1", "Alison", CallIntent::Video),
        text("2", "Alison", "anyone?"),
        call("3", "Alison", CallIntent::Video),
    ]);

    assert_eq!(rows.len(), 3);
}

#[test]
fn membership_changes_read_as_sentences() {
    let cases = [
        (
            member("1", "Lace", "Lace", MemberChange::Joined),
            "Lace joined",
        ),
        (member("2", "Lace", "Lace", MemberChange::Left), "Lace left"),
        (
            member("3", "Alison", "Jana", MemberChange::Invited),
            "Alison invited Jana",
        ),
        (
            member("4", "Jana", "Jana", MemberChange::InviteAccepted),
            "Jana joined",
        ),
        (
            member("5", "Jana", "Jana", MemberChange::InviteRejected),
            "Jana declined the invite",
        ),
        (
            member("6", "Alison", "Jana", MemberChange::InviteRevoked),
            "Alison withdrew Jana's invite",
        ),
        (
            member("7", "Alison", "rodji", MemberChange::Kicked),
            "Alison removed rodji",
        ),
        (
            member("8", "Alison", "rodji", MemberChange::Banned),
            "Alison banned rodji",
        ),
        (
            member("9", "Alison", "rodji", MemberChange::Unbanned),
            "Alison unbanned rodji",
        ),
        (
            member("10", "rodji", "rodji", MemberChange::Knocked),
            "rodji asked to join",
        ),
        (
            member("11", "Alison", "rodji", MemberChange::KnockAccepted),
            "Alison let rodji in",
        ),
        (
            member("12", "rodji", "rodji", MemberChange::KnockRetracted),
            "rodji no longer asks to join",
        ),
        (
            member("13", "Alison", "rodji", MemberChange::KnockDenied),
            "Alison turned down rodji's request to join",
        ),
    ];
    for (item, said) in cases {
        let rows = shown(std::slice::from_ref(&item));
        assert_eq!(rows, [(RowKind::State, said.to_owned())]);
    }
}

#[test]
fn profile_changes_say_what_changed() {
    let renamed = |old: Option<&str>, new: Option<&str>, avatar| {
        member(
            "1",
            "x",
            "lace",
            MemberChange::Profile {
                name: Some(NameChange {
                    old: old.map(str::to_owned),
                    new: new.map(str::to_owned),
                }),
                avatar,
            },
        )
    };
    let picture = member(
        "2",
        "Lace",
        "Lace",
        MemberChange::Profile {
            name: None,
            avatar: true,
        },
    );

    let said = |item: TimelineItem| shown(&[item])[0].1.clone();
    assert_eq!(
        said(renamed(Some("Ali"), Some("Alison"), false)),
        "Ali changed their name to Alison"
    );
    assert_eq!(
        said(renamed(None, Some("Lace"), false)),
        "@lace:example.org set their name to Lace"
    );
    assert_eq!(
        said(renamed(Some("Lace"), None, false)),
        "Lace removed their name"
    );
    assert_eq!(
        said(renamed(Some("Ali"), Some("Alison"), true)),
        "Ali changed their name to Alison and their picture"
    );
    assert_eq!(said(picture), "Lace changed their picture");
}

#[test]
fn a_member_without_a_name_is_named_by_their_handle() {
    let item = event(
        "1",
        "lacegirl",
        ItemContent::Member {
            user_id: "@lacegirl:matrix.org".to_owned(),
            name: None,
            change: MemberChange::Joined,
        },
    );

    assert_eq!(shown(&[item])[0].1, "@lacegirl:matrix.org joined");
}

#[test]
fn nothing_is_shown_for_a_change_with_nothing_to_say() {
    assert!(shown(&[member("1", "Lace", "Lace", MemberChange::Other)]).is_empty());
}

#[test]
fn a_message_after_a_notice_starts_a_new_group() {
    let rows = timeline::rows(&[
        text("1", "Jana", "hey"),
        member("2", "Jana", "Jana", MemberChange::Joined),
        text("3", "Jana", "So fun"),
    ]);

    assert!(timeline::starts_group(Some(&rows[1]), &rows[2]));
}

fn room(id: &str, from: &str, change: RoomChange) -> TimelineItem {
    event(id, from, ItemContent::Room { change })
}

#[test]
fn room_changes_read_as_sentences() {
    let cases = [
        (RoomChange::Created { from: None }, "Alison created the room"),
        (
            RoomChange::Name(Some("Selfies".to_owned())),
            "Alison changed the room name to Selfies",
        ),
        (RoomChange::Name(None), "Alison removed the room name"),
        (
            RoomChange::Topic(Some("pics only".to_owned())),
            "Alison changed the topic to \"pics only\"",
        ),
        (RoomChange::Topic(None), "Alison removed the topic"),
        (
            RoomChange::Avatar { set: true },
            "Alison changed the room picture",
        ),
        (
            RoomChange::Avatar { set: false },
            "Alison removed the room picture",
        ),
        (
            RoomChange::Encryption,
            "Alison turned on end-to-end encryption",
        ),
        (
            RoomChange::JoinRule(JoinRule::Public),
            "Alison made the room public",
        ),
        (
            RoomChange::JoinRule(JoinRule::Invite),
            "Alison made the room invite only",
        ),
        (
            RoomChange::JoinRule(JoinRule::Knock),
            "Alison let people ask to join",
        ),
        (
            RoomChange::JoinRule(JoinRule::Restricted),
            "Alison let members of a space join",
        ),
        (
            RoomChange::GuestAccess { allowed: true },
            "Alison let guests join",
        ),
        (
            RoomChange::GuestAccess { allowed: false },
            "Alison stopped guests joining",
        ),
        (
            RoomChange::HistoryVisibility(HistoryVisibility::Shared),
            "Alison made history visible to all members",
        ),
        (
            RoomChange::HistoryVisibility(HistoryVisibility::Joined),
            "Alison made history visible to members from when they joined",
        ),
        (
            RoomChange::HistoryVisibility(HistoryVisibility::Invited),
            "Alison made history visible to members from when they were invited",
        ),
        (
            RoomChange::HistoryVisibility(HistoryVisibility::WorldReadable),
            "Alison made history visible to anyone",
        ),
        (RoomChange::PowerLevels, "Alison changed the permissions"),
        (
            RoomChange::PinnedEvents,
            "Alison changed the pinned messages",
        ),
        (
            RoomChange::Address(Some("#selfies:example.org".to_owned())),
            "Alison set the room address to #selfies:example.org",
        ),
        (RoomChange::Upgraded { to: None }, "Alison upgraded this room"),
    ];
    for (change, said) in cases {
        let kind = if matches!(change, RoomChange::Created { .. }) {
            RowKind::Created
        } else {
            RowKind::State
        };
        assert_eq!(
            shown(&[room("1", "Alison", change)]),
            [(kind, said.to_owned())]
        );
    }
}

#[test]
fn an_event_photon_cannot_show_says_so_quietly() {
    let item = event(
        "1",
        "Alison",
        ItemContent::Unsupported {
            event_type: "org.example.thing".to_owned(),
        },
    );

    assert_eq!(
        shown(&[item]),
        [(
            RowKind::State,
            "Alison sent something Photon can't show yet".to_owned()
        )]
    );
}

fn at(mut item: TimelineItem, minutes: u64) -> TimelineItem {
    if let ItemBody::Event(event) = &mut item.body {
        event.timestamp_ms = TIME + minutes * 60_000;
    }
    item
}

#[test]
fn call_membership_and_unknown_room_state_are_not_shown() {
    let mut items = Vec::new();
    for (index, event_type) in [
        "org.matrix.msc3401.call.member",
        "m.call.member",
        "org.matrix.msc4143.rtc.member",
        "m.rtc.member",
        "org.example.custom",
    ]
    .into_iter()
    .enumerate()
    {
        items.push(room(
            &format!("s{index}"),
            "Lace",
            RoomChange::Other {
                event_type: event_type.to_owned(),
            },
        ));
    }
    items.push(text("m", "Lace", "hi"));

    assert_eq!(shown(&items), [(RowKind::Message, "hi".to_owned())]);
}

#[test]
fn call_notices_moments_apart_are_one_call_even_with_notices_between() {
    let rows = shown(&[
        at(call("1", "Lace", CallIntent::Video), 0),
        at(member("2", "Jana", "Jana", MemberChange::Joined), 0),
        at(call("3", "Lace", CallIntent::Video), 1),
    ]);

    assert_eq!(
        rows,
        [
            (RowKind::Call, "Lace started a video call".to_owned()),
            (RowKind::State, "Jana joined".to_owned()),
        ]
    );
}

#[test]
fn call_notices_far_apart_are_separate_calls() {
    let rows = shown(&[
        at(call("1", "Lace", CallIntent::Video), 0),
        at(call("2", "Lace", CallIntent::Video), 26),
    ]);

    assert_eq!(rows.len(), 2);
}

