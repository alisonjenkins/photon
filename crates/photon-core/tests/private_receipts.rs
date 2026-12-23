//! The privacy page decides whether reading a room is public.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::Millis;
use photon_api::RoomId;
use photon_api::mark_all_read::MarkAllReadApi;
use photon_api::room_menu::RoomMenuApi;
use photon_api::rooms::RoomsApi;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::timeline::MarkRead;
use photon_api::timeline::TimelineApi;
use photon_core::client_port::RoomsPort;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!room:example.org";

/// Whether the receipt of a room just opened is private, with receipts shown as `shown`.
fn is_private(shown: bool) -> bool {
    let client = fake_client().with_room(room_summary(ROOM), vec![message_from_other("a", "hi")]);
    let core = fake_core(&client);
    let _session = fresh_signed_in(&core);
    core.edit_setting("privacy", "read_receipts", Edit::Toggle(shown))
        .expect("the page takes it");
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    let MarkRead::Send(receipt) = core.mark_read(Millis(0)) else {
        panic!("a receipt was due");
    };
    block_on(receipt);
    assert_eq!(client.receipts_sent(ROOM), 1);
    client.last_receipt_was_private(ROOM)
}

#[test]
fn marking_a_room_read_from_the_list_is_private_too() {
    let client = fake_client().with_room(room_summary(ROOM), vec![message_from_other("a", "hi")]);
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    core.edit_setting("privacy", "read_receipts", Edit::Toggle(false))
        .expect("the page takes it");
    core.open_room_menu(&RoomId::new(ROOM));
    block_on(core.mark_room_read(&session).expect("it asks"));
    assert_eq!(client.receipts_sent(ROOM), 1);
    assert!(client.last_receipt_was_private(ROOM));
}

#[test]
fn marking_every_listed_room_read_is_private_too() {
    let mut waiting = room_summary(ROOM);
    waiting.unread.messages = 1;
    waiting.unread.notifications = 1;
    let client = fake_client().with_room(waiting, vec![message_from_other("a", "hi")]);
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    core.edit_setting("privacy", "read_receipts", Edit::Toggle(false))
        .expect("the page takes it");
    block_on(core.mark_listed_read(&session).expect("it asks"));
    assert_eq!(client.receipts_sent(ROOM), 1);
    assert!(client.last_receipt_was_private(ROOM));
}

#[test]
fn marking_a_room_read_from_its_notification_is_private_too() {
    let client = fake_client().with_room(room_summary(ROOM), vec![message_from_other("a", "hi")]);
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    core.edit_setting("privacy", "read_receipts", Edit::Toggle(false))
        .expect("the page takes it");
    block_on(core.mark_notified_read(&session, &RoomId::new(ROOM)).expect("it asks"));
    assert_eq!(client.receipts_sent(ROOM), 1);
    assert!(client.last_receipt_was_private(ROOM));
}

#[test]
fn a_receipt_is_private_only_when_the_user_hides_what_they_read() {
    assert!(!is_private(true));
    assert!(is_private(false));
}
