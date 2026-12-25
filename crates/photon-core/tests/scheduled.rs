//! Messages to send later, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

mod support;

use std::cell::Cell;
use std::time::Duration;

use photon_api::DraftId;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::drafts::DraftEdit;
use photon_api::drafts::DraftsApi;
use photon_api::kept_drafts::KeptDraftsApi;
use photon_api::rooms::RoomsApi;
use photon_api::scheduled::NotScheduled;
use photon_api::scheduled::ScheduledApi;
use photon_api::scheduled::ScheduledRow;
use photon_api::scheduled::ScheduledState;
use photon_api::scheduled::SendAt;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::fresh_signed_in;
use support::signed_in_core;

const ROOM: &str = "!room:example.org";
const OTHER: &str = "!other:example.org";
const MINUTE: u64 = 60 * 1000;

thread_local! {
    /// 2026-03-28 15:30 UTC.
    static NOW: Cell<u64> = const { Cell::new(1_774_711_800_000) };
}

fn now() -> u64 {
    NOW.get()
}

fn pass(minutes: u64) {
    NOW.set(now().saturating_add(minutes.saturating_mul(MINUTE)));
}

fn in_minutes(minutes: u64) -> SendAt {
    SendAt::At(now().saturating_add(minutes.saturating_mul(MINUTE)))
}

fn client() -> FakeClient {
    fake_client()
        .with_room(support::room_summary(ROOM), Vec::new())
        .with_room(support::room_summary(OTHER), Vec::new())
}

/// One launch of the app: signed in, with what was put aside before back.
fn launch(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, session) = signed_in_core(client);
    core.set_wall_clock(now);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    block_on(core.read_scheduled(&session));
    (core, session)
}

fn composer(room: &str) -> DraftId {
    DraftId::Composer(RoomId::new(room))
}

fn write(core: &FakeCore, id: &DraftId, text: &str) {
    let edit = DraftEdit::Insert {
        at: 0,
        text: text.to_owned(),
    };
    core.edit_draft(id, edit).expect("the text goes in");
}

fn put_aside(core: &FakeCore, session: &Session<SignedIn>, id: &DraftId, text: &str, at: &SendAt) {
    write(core, id, text);
    let keeping = core.schedule(session, id, at).expect("it waits");
    block_on(keeping).expect("it is kept");
}

fn rows(core: &FakeCore) -> Vec<ScheduledRow> {
    core.scheduled().snapshot().rows.to_vec()
}

fn sent(core: &FakeCore) -> Vec<(String, String)> {
    let sent = core.port().sent_messages();
    sent.into_iter().map(|one| (one.room_id, one.body)).collect()
}

fn went(room: &str, text: &str) -> (String, String) {
    (room.to_owned(), text.to_owned())
}

#[test]
fn a_message_goes_when_its_time_comes_and_not_before() {
    let (core, session) = launch(&client());
    put_aside(&core, &session, &composer(ROOM), "second", &in_minutes(20));
    put_aside(&core, &session, &composer(OTHER), "first", &in_minutes(10));
    assert_eq!(&*core.draft(&composer(ROOM)).text, "", "the draft is free again");
    let texts: Vec<_> = rows(&core).iter().map(|row| row.text.to_string()).collect();
    assert_eq!(texts, ["first", "second"], "the next one is first");
    assert_eq!(&*rows(&core)[0].when, "Saturday 28 March 2026 at 15:40");

    block_on(core.send_due(&session));
    assert!(sent(&core).is_empty());
    assert_eq!(core.next_scheduled(), Some(Duration::from_mins(1)));
    pass(10);
    assert!(core.next_scheduled() < Some(Duration::from_secs(1)));
    block_on(core.send_due(&session));
    assert_eq!(sent(&core), [went(OTHER, "first")]);
    pass(30);
    block_on(core.send_due(&session));
    assert_eq!(sent(&core), [went(OTHER, "first"), went(ROOM, "second")]);
    assert!(rows(&core).is_empty());
    assert!(core.next_scheduled().is_none());
}

#[test]
fn what_waits_survives_a_restart_and_goes_if_it_is_not_long_past() {
    let client = client();
    let (core, session) = launch(&client);
    let thread = DraftId::Thread {
        room: RoomId::new(OTHER),
        root: EventId::new("$root"),
    };
    put_aside(&core, &session, &thread, "in the thread", &in_minutes(70));
    put_aside(&core, &session, &composer(ROOM), "too late", &in_minutes(5));

    pass(75);
    let (core, session) = launch(&client);
    assert_eq!(rows(&core).len(), 2);
    block_on(core.send_due(&session));
    let sent = core.port().sent_messages();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].thread_root.as_deref(), Some("$root"));
    assert_eq!(rows(&core)[0].state, ScheduledState::Missed);
    assert!(core.next_scheduled().is_none(), "it waits for the user");

    // Another launch does not lose it, and the user can still send it.
    let (core, session) = launch(&client);
    block_on(core.send_due(&session));
    let id = rows(&core)[0].id;
    block_on(core.send_scheduled_now(&session, id).expect("it is there"));
    assert_eq!(core.port().sent_messages().len(), 1);
    assert!(rows(&core).is_empty());
    assert!(rows(&launch(&client).0).is_empty());
}

#[test]
fn a_message_the_app_closed_on_is_asked_about_and_not_sent_twice() {
    let client = client();
    let (core, session) = launch(&client);
    put_aside(&core, &session, &composer(ROOM), "hello", &in_minutes(5));
    pass(5);
    // It went, but the app ended before that was written down.
    client.fail_next(Operation::SendMessage, "no");
    block_on(core.send_due(&session));
    let kept = client.kept_scheduled().expect("read").expect("kept");
    let half_way = kept.replacen("\"message\"", "\"sending\":true,\"message\"", 1);
    client.keep_scheduled(Some(half_way)).expect("kept");

    let (core, session) = launch(&client);
    block_on(core.send_due(&session));
    assert!(sent(&core).is_empty());
    assert_eq!(rows(&core)[0].state, ScheduledState::Unsure);
}

#[test]
fn a_failed_send_keeps_the_message() {
    let client = client();
    let (core, session) = launch(&client);
    put_aside(&core, &session, &composer(ROOM), "hello", &in_minutes(5));
    pass(5);
    client.fail_next(Operation::SendMessage, "no");
    block_on(core.send_due(&session));
    let row = rows(&core).remove(0);
    assert_eq!((row.state, &*row.text), (ScheduledState::NotSent, "hello"));
    block_on(core.send_scheduled_now(&session, row.id).expect("it can be sent again"));
    assert!(rows(&core).is_empty());
}

#[test]
fn one_taken_back_goes_after_what_was_written_since() {
    let client = client();
    let (core, session) = launch(&client);
    put_aside(&core, &session, &composer(ROOM), "lunch?", &in_minutes(5));
    write(&core, &composer(ROOM), "or dinner?");
    let id = rows(&core)[0].id;
    let (draft, keeping) = core.take_back_scheduled(&session, id).expect("it is there");
    block_on(keeping);
    assert_eq!(draft, composer(ROOM));
    assert_eq!(&*core.draft(&draft).text, "or dinner?\nlunch?");
    assert!(core.drafted_rooms().snapshot().contains(&RoomId::new(ROOM)));
    assert!(rows(&launch(&client).0).is_empty(), "it is not kept twice");
}

#[test]
fn what_cannot_wait_is_refused_and_stays_in_the_composer() {
    let client = client();
    let (core, session) = launch(&client);
    let draft = composer(ROOM);
    let refused = |at: &SendAt| core.schedule(&session, &draft, at).err();
    assert_eq!(refused(&in_minutes(5)), Some(NotScheduled::Empty));
    write(&core, &draft, "/leave");
    assert_eq!(refused(&in_minutes(5)), Some(NotScheduled::Command));
    core.clear_draft(&draft);
    write(&core, &draft, "hello");
    assert_eq!(refused(&SendAt::At(now())), Some(NotScheduled::Past));
    assert_eq!(refused(&SendAt::Typed("soon".to_owned())), Some(NotScheduled::NotATime));

    client.fail_next(Operation::KeepScheduled, "no");
    let keeping = core.schedule(&session, &draft, &in_minutes(5)).expect("it waits");
    assert_eq!(block_on(keeping), Err(NotScheduled::NotKept));
    assert_eq!(&*core.draft(&draft).text, "hello");
    assert!(rows(&core).is_empty());
}

#[test]
fn a_dropped_message_and_those_of_an_account_that_signed_out_are_gone() {
    let client = client();
    let (core, session) = launch(&client);
    put_aside(&core, &session, &composer(ROOM), "one", &in_minutes(5));
    put_aside(&core, &session, &composer(ROOM), "two", &in_minutes(6));
    let id = rows(&core)[0].id;
    block_on(core.drop_scheduled(&session, id).expect("it is there"));
    assert_eq!(rows(&core).len(), 1);
    block_on(core.sign_out(session));
    assert!(rows(&core).is_empty());
}

#[test]
fn a_message_is_not_sent_once_its_account_is_no_longer_in_use() {
    let client = client();
    let (core, session) = launch(&client);
    put_aside(&core, &session, &composer(ROOM), "hello", &in_minutes(5));
    let id = rows(&core)[0].id;
    let sending = core.send_scheduled_now(&session, id).expect("it is there");
    drop(block_on(core.sign_out(session)));
    let _next = fresh_signed_in(&core);
    block_on(sending);
    assert!(sent(&core).is_empty());
}
