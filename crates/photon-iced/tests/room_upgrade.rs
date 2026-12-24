//! Following a room to the one that replaced it, in the iced window (spec 021 S10), over the
//! real core and its in-memory back-end.
#![allow(clippy::panic)]

mod support;

use photon_client::{FoundRoom, ItemBody, ItemContent, RoomChange, RoomEntry, RoomSummary, RoomVersions, TimelineItem};
use photon_core::FakeCore;
use photon_iced::shell::{Message, Shell};
use support::{click, client, message_from_bob, room, send, shell, shows};

const OLD: &str = "!old:example.org";
const NEW: &str = "!new:example.org";
const OPEN_NEW_ROOM: &str = "Open the new room";

fn notice(change: RoomChange) -> TimelineItem {
    let mut item = message_from_bob("up", "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::Room { change };
    }
    item
}

fn upgraded() -> TimelineItem {
    notice(RoomChange::Upgraded {
        to: Some(NEW.to_owned()),
    })
}

fn in_old_room(client: photon_client::fake::FakeClient) -> Shell<FakeCore> {
    let mut shell = shell(client.with_room(room(OLD, "Old hall"), vec![upgraded()]));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Old hall");
    send(&mut shell, Message::CoreChanged);
    shell
}

fn open_room(shell: &mut Shell<FakeCore>) -> Option<&str> {
    shell.gui().open_room_id().map(photon_api::RoomId::as_str)
}

#[test]
fn the_notice_opens_the_new_room_when_already_in_it() {
    let mut shell = in_old_room(client().with_room(room(NEW, "New hall"), Vec::new()));
    click(&mut shell, OPEN_NEW_ROOM);
    assert_eq!(open_room(&mut shell), Some(NEW));
}

#[test]
fn the_notice_offers_to_join_a_new_room_not_joined_yet() {
    let new = FoundRoom {
        room_id: NEW.to_owned(),
        name: Some("New hall".to_owned()),
        topic: None,
        avatar: None,
        people: 2,
        space: false,
        entry: RoomEntry::Open,
        requests: photon_client::JoinRequests::Closed,
        joined: false,
    };
    let mut shell = in_old_room(client().with_room_elsewhere(NEW, new));
    click(&mut shell, OPEN_NEW_ROOM);
    assert!(shows(&shell, "New hall"), "the new room was not looked up");
    click(&mut shell, "Join");
    assert_eq!(open_room(&mut shell), Some(NEW));
}

#[test]
fn the_old_room_leaves_the_list_and_opens_from_the_new_one() {
    let old = RoomSummary {
        versions: RoomVersions {
            before: None,
            after: Some(NEW.to_owned()),
        },
        ..room(OLD, "Old hall")
    };
    let new = RoomSummary {
        versions: RoomVersions {
            before: Some(OLD.to_owned()),
            after: None,
        },
        ..room(NEW, "New hall")
    };
    let created = notice(RoomChange::Created {
        from: Some(OLD.to_owned()),
    });
    let client = client()
        .with_room(old, vec![message_from_bob("m1", "long ago")])
        .with_room(new, vec![created]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Old hall"), "the replaced room is listed");
    click(&mut shell, "New hall");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "See older messages");
    send(&mut shell, Message::CoreChanged);
    assert_eq!(open_room(&mut shell), Some(OLD));
    assert!(shows(&shell, "long ago"));
}
