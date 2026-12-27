//! The open timeline's shared state: sync, stale history pages, pending sends, the
//! moderation flag, focus and typing, with no Bevy and no network.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_client::ListDiff;
use photon_client::fake::FakeClient;
use photon_api::session::{Session, SignedIn};
use photon_api::Millis;
use photon_api::timeline::{OutgoingMessage, OutgoingStatus, TimelineApi};
use photon_core::FakeCore;
use photon_core::timeline::Receipting;
use photon_core::client_port::{RoomsPort, TimelineUpdate};
use support::{
    block_on, fake_client, fake_core, fresh_signed_in, message_from_other, room_summary,
};

const ROOM: &str = "!room:example.org";
const OTHER: &str = "!other:example.org";

fn open_room() -> (FakeCore, FakeClient, Session<SignedIn>) {
    let client = fake_client();
    let _ = client
        .clone()
        .with_room(room_summary(ROOM), vec![message_from_other("$m0", "hello")]);
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    (core, client, session)
}

fn reset(room: &str) -> TimelineUpdate {
    TimelineUpdate {
        room_id: room.to_owned(),
        around: None,
        unread_from: None,
        diffs: vec![ListDiff::Reset { values: Vec::new() }],
    }
}

fn outgoing(core: &FakeCore) -> OutgoingStatus {
    core.timeline().snapshot().outgoing.clone()
}

#[test]
fn a_reset_marks_the_timeline_synced() {
    let core = fake_core(&fake_client());
    core.show_room(Some(ROOM));
    assert!(!core.timeline_service().synced(), "synced before any reset");

    core.timeline_service().apply_batch(reset(ROOM));

    assert!(core.timeline_service().synced());
}

#[test]
fn an_older_page_asked_for_before_the_room_was_shown_again_is_dropped() {
    let core = fake_core(&fake_client());
    core.show_room(Some(ROOM));
    core.timeline_service().apply_batch(reset(ROOM));
    let first = core
        .timeline_service()
        .begin_older()
        .expect("history can be asked for");

    core.show_room(Some(ROOM));
    core.timeline_service().apply_batch(reset(ROOM));
    let _second = core
        .timeline_service()
        .begin_older()
        .expect("history can be asked for again");

    core.timeline_service()
        .older_done(&first, Ok(true), core.port());

    assert!(
        !core.timeline().snapshot().at_start,
        "a page from the old showing marked the start reached"
    );
}

/// Ask for one page of older history that brings nothing and does not reach the start.
fn empty_page(core: &FakeCore) {
    let service = core.timeline_service();
    let asked = service.begin_older().expect("history can be asked for");
    service.older_done(&asked, Ok(false), core.port());
}

#[test]
fn pages_that_never_bring_anything_stop_until_asked_again() {
    let core = fake_core(&fake_client());
    core.show_room(Some(ROOM));
    core.timeline_service().apply_batch(reset(ROOM));
    let failed = || core.timeline().snapshot().older_failed;

    for _ in 0..49 {
        empty_page(&core);
    }
    assert!(!failed(), "gave up too soon");
    empty_page(&core);
    assert!(failed(), "asks for ever");

    empty_page(&core);
    assert!(!failed(), "asking again did not start afresh");
}

#[test]
fn a_page_that_brings_something_starts_the_count_of_empty_ones_again() {
    let core = fake_core(&fake_client());
    core.show_room(Some(ROOM));
    let service = core.timeline_service();
    service.apply_batch(reset(ROOM));
    for _ in 0..49 {
        empty_page(&core);
    }
    let asked = service.begin_older().expect("history can be asked for");
    service.apply_batch(TimelineUpdate {
        room_id: ROOM.to_owned(),
        around: None,
        unread_from: None,
        diffs: vec![ListDiff::PushFront {
            value: message_from_other("older", "hello"),
        }],
    });
    service.older_done(&asked, Ok(false), core.port());

    empty_page(&core);

    assert!(!core.timeline().snapshot().older_failed);
}

#[test]
fn a_pending_send_is_still_counted_after_showing_another_room() {
    let (core, _, session) = open_room();
    let sending = core.send(&session, OutgoingMessage::text("hello"));
    assert_eq!(outgoing(&core).pending, 1);

    core.show_room(Some(OTHER));

    assert_eq!(outgoing(&core).pending, 1);
    drop(sending);
}

#[test]
fn the_moderation_flag_is_exactly_what_was_set() {
    let core = fake_core(&fake_client());
    let service = core.timeline_service();
    assert!(
        !service.redact_others(),
        "an ordinary room starts unmoderated"
    );

    service.set_redact_others(true);
    assert!(service.redact_others());

    service.set_redact_others(false);
    assert!(!service.redact_others());
}

#[test]
fn refocusing_an_app_that_has_focus_leaves_the_line_where_it_was() {
    let (core, _, _) = open_room();
    core.focus_changed(true);

    core.port()
        .deliver(ROOM, message_from_other("$late", "hello"));
    core.pump();

    let vm = core.timeline().snapshot();
    assert_eq!(
        vm.new_messages, 0,
        "a message after refocusing counted as new"
    );
    assert!(vm.new_messages_line.is_none());
}

#[test]
fn typing_from_the_port_room_is_not_shown_once_another_room_is_shown() {
    let (core, client, _) = open_room();
    core.show_room(Some(OTHER));
    client.set_others_typing(ROOM, &["@bob:example.org"]);
    core.pump();

    assert!(core.timeline().snapshot().typing.is_empty());
}

#[test]
fn what_is_said_around_the_rows_leaves_them_as_they_are() {
    let (core, client, _session) = open_room();
    let service = core.timeline_service();
    let rows = || Arc::clone(&core.timeline().snapshot().rows);
    let before = rows();

    client.set_others_typing(ROOM, &["Bob"]);
    core.pump();
    assert_eq!(core.timeline().snapshot().typing.len(), 1);
    assert!(Arc::ptr_eq(&before, &rows()), "typing built the rows again");

    if let Receipting::Send { showing, latest } = service.begin_receipt(Millis(0)) {
        service.receipt_done(&showing, latest, Ok(()));
    }
    assert!(core.timeline().snapshot().read_up_to.is_some());
    assert!(Arc::ptr_eq(&before, &rows()), "a receipt built the rows again");

    empty_page(&core);
    assert!(Arc::ptr_eq(&before, &rows()), "a page with nothing in it built the rows again");

    // A message that comes in along with someone typing still shows.
    client.set_others_typing(ROOM, &[]);
    core.port().deliver(ROOM, message_from_other("$m1", "and this"));
    core.pump();
    assert_eq!(core.timeline().snapshot().typing.len(), 0);
    assert_eq!(rows().len(), before.len() + 1);
}

#[test]
fn a_message_that_came_while_history_loaded_shows_with_it() {
    let (core, _client, _session) = open_room();
    let service = core.timeline_service();
    let asked = service.begin_older().expect("history can be asked for");
    core.port().deliver(ROOM, message_from_other("$m1", "meanwhile"));
    service.older_done(&asked, Ok(true), core.port());
    let shown = core.timeline().snapshot();
    assert!(shown.at_start);
    assert_eq!(shown.rows.len(), 2);
}
