//! Marking every listed room read, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::RoomId;
use photon_api::mark_all_read::MarkAllReadApi;
use photon_api::navigation::{NavigationApi, RailEntry, RoomFilter};
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_client::fake::{FakeClient, Operation};
use photon_client::{Membership, RoomKind, RoomSummary, UnreadCounts};
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

const BUSY: &str = "!busy:example.org";
const LOUD: &str = "!loud:example.org";
const QUIET: &str = "!quiet:example.org";
const BOB: &str = "!bob:example.org";
const INVITE: &str = "!invite:example.org";

fn unread(id: &str, highlights: u64) -> RoomSummary {
    RoomSummary {
        unread: UnreadCounts {
            messages: 2,
            notifications: 2,
            highlights,
        },
        ..room_summary(id)
    }
}

fn listed() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let bob = RoomSummary {
        kind: RoomKind::Direct,
        ..unread(BOB, 0)
    };
    let invite = RoomSummary {
        membership: Membership::Invited,
        ..unread(INVITE, 0)
    };
    let client = [unread(BUSY, 0), unread(LOUD, 1), room_summary(QUIET), bob, invite]
        .into_iter()
        .fold(fake_client(), |client, room| client.with_room(room, Vec::new()));
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session, client)
}

fn sent(client: &FakeClient) -> [u32; 5] {
    [BUSY, LOUD, QUIET, BOB, INVITE]
        .map(|room| u32::try_from(client.receipts_sent(room)).unwrap_or(u32::MAX))
}

fn offers(core: &FakeCore) -> bool {
    core.navigation().snapshot().unread
}

#[test]
fn only_the_unread_rooms_of_the_shown_entry_are_marked() {
    let (core, session, client) = listed();
    assert!(offers(&core));
    block_on(core.mark_listed_read(&session).expect("it asks"));
    core.poll_room_list(&session);
    assert_eq!(sent(&client), [1, 1, 0, 0, 0]);
    assert!(!offers(&core), "an invite counts as something to mark");
    assert!(core.mark_listed_read(&session).is_none());

    core.show_rail_entry(RailEntry::People);
    assert!(offers(&core));
    block_on(core.mark_listed_read(&session).expect("it asks"));
    assert_eq!(sent(&client), [1, 1, 0, 1, 0]);
}

#[test]
fn a_filter_narrows_what_is_marked() {
    let (core, session, client) = listed();
    core.filter_rooms(RoomFilter::Mentions);
    block_on(core.mark_listed_read(&session).expect("it asks"));
    assert_eq!(sent(&client), [0, 1, 0, 0, 0]);
}

#[test]
fn a_room_that_is_refused_does_not_stop_the_others() {
    let (core, session, client) = listed();
    client.fail_next(Operation::MarkRead, "down");
    let run = core.mark_listed_read(&session).expect("it asks");
    assert!(core.mark_all_read().snapshot().busy);
    assert!(core.mark_listed_read(&session).is_none(), "two runs at once");
    block_on(run);
    core.poll_room_list(&session);
    let [busy, loud, ..] = sent(&client);
    assert_eq!(busy + loud, 1);
    let shown = core.mark_all_read().snapshot();
    assert!(!shown.busy && shown.failure.is_some());
    assert!(offers(&core), "the refused room cannot be tried again");
}

#[test]
fn a_room_opened_through_a_filter_and_read_is_not_marked_again() {
    let (core, session, client) = listed();
    core.filter_rooms(RoomFilter::Unread);
    block_on(core.open_room(&session, RoomId::new(QUIET))).expect("it opens");
    block_on(core.mark_listed_read(&session).expect("it asks"));
    assert_eq!(sent(&client)[2], 0);
}

#[test]
fn signing_out_forgets_a_failure() {
    let (core, session, client) = listed();
    client.fail_next(Operation::MarkRead, "down");
    block_on(core.mark_listed_read(&session).expect("it asks"));
    assert!(core.mark_all_read().snapshot().failure.is_some());
    let _ = block_on(core.sign_out(session));
    assert!(core.mark_all_read().snapshot().failure.is_none());
}
