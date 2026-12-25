//! The open room's timeline through `TimelineApi`, with no Bevy and no network: the contract
//! suite over the fake port, and the receipt retry policy.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::cell::Cell;

use photon_client::fake::{FakeClient, Operation};
use photon_client::{ItemBody, ListDiff, TimelineItem};
use photon_api::Millis;
use photon_api::contract::timeline::{TimelineSubject, timeline_contract};
use photon_api::rooms::RoomsApi;
use photon_api::session::{BoxFuture, Session, SignedIn};
use photon_api::timeline::{MarkRead, TimelineApi};
use photon_core::FakeCore;
use photon_core::client_port::{RoomsPort, TimelineUpdate};
use photon_core::timeline::{latest_remote_event, retry_delay};
use support::{
    block_on, fake_client, fake_core, fresh_signed_in, message_from_other, own_message,
    room_summary,
};

struct Fake {
    core: FakeCore,
    client: FakeClient,
    rooms: Cell<u32>,
}

impl Fake {
    fn new() -> Self {
        let client = fake_client();
        Self {
            core: fake_core(&client),
            client,
            rooms: Cell::new(0),
        }
    }
}

impl TimelineApi for Fake {
    fn timeline(&self) -> &photon_api::Observable<photon_api::timeline::TimelineVm> {
        self.core.timeline()
    }
    fn show_room(&self, room: Option<&str>) {
        self.core.show_room(room);
    }
    fn pump(&self) {
        self.core.pump();
    }
    fn parse_event_id(&self, text: &str) -> Option<photon_api::EventId> {
        self.core.parse_event_id(text)
    }
    fn parse_user_id(&self, text: &str) -> Option<photon_api::UserId> {
        self.core.parse_user_id(text)
    }
    fn send(
        &self,
        session: &Session<SignedIn>,
        message: photon_api::timeline::OutgoingMessage,
    ) -> BoxFuture<Result<(), photon_api::timeline::TimelineError>> {
        self.core.send(session, message)
    }
    fn load_older(&self) -> Option<BoxFuture<()>> {
        self.core.load_older()
    }
    fn send_file(
        &self,
        session: &Session<SignedIn>,
        file: photon_api::timeline::FileToSend,
    ) -> BoxFuture<Result<(), photon_api::timeline::SendFileFailed>> {
        self.core.send_file(session, file)
    }
    fn retry_send(
        &self,
        session: &Session<SignedIn>,
        message: &photon_api::UnsentId,
    ) -> BoxFuture<Result<(), photon_api::timeline::TimelineError>> {
        self.core.retry_send(session, message)
    }
    fn delete_unsent(
        &self,
        session: &Session<SignedIn>,
        message: &photon_api::UnsentId,
    ) -> BoxFuture<Result<(), photon_api::timeline::TimelineError>> {
        self.core.delete_unsent(session, message)
    }
    fn redact(
        &self,
        session: &Session<SignedIn>,
        event: &photon_api::EventId,
        cap: &photon_api::capabilities::CanRedact,
        reason: &str,
    ) -> BoxFuture<Result<(), photon_api::timeline::TimelineError>> {
        self.core.redact(session, event, cap, reason)
    }
    fn react(
        &self,
        session: &Session<SignedIn>,
        event: &photon_api::EventId,
        key: &str,
    ) -> BoxFuture<Result<(), photon_api::timeline::TimelineError>> {
        self.core.react(session, event, key)
    }
    fn edit(
        &self,
        session: &Session<SignedIn>,
        event: &photon_api::EventId,
        body: String,
        cap: &photon_api::capabilities::CanEdit,
    ) -> BoxFuture<Result<(), photon_api::timeline::EditFailed>> {
        self.core.edit(session, event, body, cap)
    }
    fn thread(&self) -> &photon_api::Observable<photon_api::timeline::ThreadVm> {
        self.core.thread()
    }
    fn open_thread(
        &self,
        session: &Session<SignedIn>,
        root: &photon_api::EventId,
    ) -> BoxFuture<Result<(), photon_api::timeline::ThreadFailed>> {
        self.core.open_thread(session, root)
    }
    fn close_thread(&self) {
        self.core.close_thread();
    }
    fn mark_read(&self, now: Millis) -> MarkRead {
        self.core.mark_read(now)
    }
    fn notice_typing(&self, id: &photon_api::DraftId, now: Millis) -> Option<BoxFuture<()>> {
        self.core.notice_typing(id, now)
    }

    fn focus_changed(&self, focused: bool) {
        self.core.focus_changed(focused);
    }
}

impl TimelineSubject for Fake {
    fn block_on<T>(&self, future: BoxFuture<T>) -> T {
        block_on(future)
    }

    fn signed_in(&self) -> Session<SignedIn> {
        fresh_signed_in(&self.core)
    }

    fn open_room(&self, messages: &[&str], older: &[&str]) -> String {
        let _ = fresh_signed_in(&self.core);
        let n = self.rooms.get().saturating_add(1);
        self.rooms.set(n);
        let id = format!("!room{n}:example.org");
        let items = |bodies: &[&str], prefix: &str| {
            bodies
                .iter()
                .enumerate()
                .map(|(at, body)| message_from_other(&format!("{id}-{prefix}{at}"), body))
                .collect::<Vec<_>>()
        };
        let _ = self
            .client
            .clone()
            .with_room(room_summary(&id), items(messages, "n"))
            .with_history(&id, items(older, "o"));
        block_on(self.core.port().open_room(id.clone())).expect("the room opens");
        id
    }

    fn open_room_with_own_message(&self, body: &str) -> String {
        let _ = fresh_signed_in(&self.core);
        let n = self.rooms.get().saturating_add(1);
        self.rooms.set(n);
        let id = format!("!room{n}:example.org");
        let _ = self.client.clone().with_room(
            room_summary(&id),
            vec![own_message(&format!("{id}-own"), body)],
        );
        block_on(self.core.port().open_room(id.clone())).expect("the room opens");
        id
    }

    fn open_unread_room(&self, messages: &[&str], unread: u64) -> String {
        let session = fresh_signed_in(&self.core);
        let n = self.rooms.get().saturating_add(1);
        self.rooms.set(n);
        let id = format!("!room{n}:example.org");
        let mut summary = room_summary(&id);
        summary.unread.messages = unread;
        summary.unread.notifications = unread;
        let items = messages
            .iter()
            .enumerate()
            .map(|(at, body)| message_from_other(&format!("{id}-n{at}"), body))
            .collect();
        let _ = self.client.clone().with_room(summary, items);
        block_on(self.core.start_room_list(&session)).expect("the room list opens");
        self.core.poll_room_list(&session);
        block_on(self.core.port().open_room(id.clone())).expect("the room opens");
        id
    }

    fn others_say(&self, room: &str, body: &str) {
        let n = self.rooms.get().saturating_add(1);
        self.rooms.set(n);
        self.core
            .port()
            .deliver(room, message_from_other(&format!("{room}-said{n}"), body));
    }

    fn others_typing(&self, room: &str, names: &[&str]) {
        self.client.set_others_typing(room, names);
    }

    fn receipts_sent(&self, room: &str) -> u32 {
        self.client.receipts_sent(room)
    }

    fn open_room_with_thread(&self, root: &str, replies: &[&str]) -> String {
        let _ = fresh_signed_in(&self.core);
        let n = self.rooms.get().saturating_add(1);
        self.rooms.set(n);
        let id = format!("!room{n}:example.org");
        let mut first = message_from_other(&format!("{id}-root"), root);
        let root_id = format!("${id}-root");
        if let ItemBody::Event(event) = &mut first.body {
            event.thread_replies = u32::try_from(replies.len()).expect("a few replies");
        }
        let mut items = vec![first];
        items.extend(replies.iter().enumerate().map(|(at, body)| {
            let mut reply = message_from_other(&format!("{id}-r{at}"), body);
            if let ItemBody::Event(event) = &mut reply.body {
                event.thread_root = Some(root_id.clone());
            }
            reply
        }));
        let _ = self.client.clone().with_room(room_summary(&id), items);
        block_on(self.core.port().open_room(id.clone())).expect("the room opens");
        id
    }

    fn refuse_next_send(&self) {
        self.client
            .leave_next_unsent(photon_client::SendFailure::TooLarge);
    }

    fn refuse_next_thread(&self) {
        self.client
            .fail_next(Operation::OpenTimeline, "secret-internal-detail");
    }
}

#[test]
fn the_fake_core_passes_the_timeline_contract() {
    let result = timeline_contract(Fake::new);
    assert!(result.is_ok(), "{}", result.expect_err("checked above"));
}

#[test]
fn the_wait_after_a_failed_receipt_doubles_up_to_a_minute() {
    let waits: Vec<u64> = (0..8).map(|n| retry_delay(n).as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);
    assert_eq!(retry_delay(u32::MAX).as_secs(), 60);
}

#[test]
fn the_latest_remote_event_skips_local_echoes() {
    let items = vec![
        message_from_other("a", "one"),
        message_from_other("b", "two"),
    ];
    assert_eq!(latest_remote_event(&items), Some("$b"));
    assert_eq!(latest_remote_event(&[]), None);
}

fn marker(id: &str) -> TimelineItem {
    TimelineItem {
        id: id.to_owned(),
        body: ItemBody::ReadMarker,
    }
}

fn batch(room: &str, diffs: Vec<ListDiff<TimelineItem>>) -> TimelineUpdate {
    TimelineUpdate {
        room_id: room.to_owned(),
        around: None,
        unread_from: None,
        diffs,
    }
}

fn item_ids(core: &FakeCore) -> Vec<String> {
    core.timeline_service()
        .items()
        .into_iter()
        .map(|item| item.id)
        .collect()
}

#[test]
fn a_batch_from_the_old_timeline_before_the_reset_is_dropped_not_an_error() {
    let core = fake_core(&fake_client());
    core.show_room(Some("!r:example.org"));

    core.timeline_service().apply_batch(batch(
        "!r:example.org",
        vec![ListDiff::Set {
            index: 40,
            value: marker("old"),
        }],
    ));

    assert!(item_ids(&core).is_empty());
    assert_eq!(core.timeline().snapshot().failure, None);
}

#[test]
fn the_reset_starts_the_list_and_later_batches_apply() {
    let core = fake_core(&fake_client());
    core.show_room(Some("!r:example.org"));
    let service = core.timeline_service();

    service.apply_batch(batch(
        "!r:example.org",
        vec![ListDiff::Reset {
            values: vec![marker("a"), marker("b")],
        }],
    ));
    service.apply_batch(batch(
        "!r:example.org",
        vec![ListDiff::PushBack { value: marker("c") }],
    ));

    assert_eq!(item_ids(&core), ["a", "b", "c"]);
}

#[test]
fn a_batch_for_another_room_is_dropped() {
    let core = fake_core(&fake_client());
    core.show_room(Some("!r:example.org"));

    core.timeline_service().apply_batch(batch(
        "!other:example.org",
        vec![ListDiff::Reset {
            values: vec![marker("a")],
        }],
    ));

    assert!(item_ids(&core).is_empty());
    assert!(!core.timeline_service().synced());
}

#[test]
fn a_batch_that_does_not_fit_after_the_reset_marks_the_timeline_out_of_sync() {
    let core = fake_core(&fake_client());
    core.show_room(Some("!r:example.org"));
    let service = core.timeline_service();
    service.apply_batch(batch(
        "!r:example.org",
        vec![ListDiff::Reset { values: Vec::new() }],
    ));

    service.apply_batch(batch("!r:example.org", vec![ListDiff::Remove { index: 3 }]));

    assert_eq!(
        core.timeline().snapshot().failure,
        Some(photon_api::timeline::TimelineFailure::OutOfSync)
    );
}

#[test]
fn a_reset_clears_an_earlier_failure() {
    let core = fake_core(&fake_client());
    core.show_room(Some("!r:example.org"));
    let service = core.timeline_service();
    service.apply_batch(batch(
        "!r:example.org",
        vec![ListDiff::Reset { values: Vec::new() }],
    ));
    service.apply_batch(batch("!r:example.org", vec![ListDiff::Remove { index: 3 }]));

    service.apply_batch(batch(
        "!r:example.org",
        vec![ListDiff::Reset {
            values: vec![marker("a")],
        }],
    ));

    assert_eq!(core.timeline().snapshot().failure, None);
}

#[test]
fn a_receipt_that_failed_is_sent_again_after_a_wait_and_then_no_more() {
    let subject = Fake::new();
    let room = subject.open_room(&["one", "two"], &[]);
    subject.show_room(Some(&room));
    subject.pump();
    subject
        .client
        .fail_next(Operation::MarkRead, "homeserver unreachable");

    let MarkRead::Send(first) = subject.mark_read(Millis(5_000)) else {
        panic!("the first receipt is sent at once");
    };
    block_on(first);
    let vm = subject.timeline().snapshot();
    assert!(vm.receipt_failed && vm.read_up_to.is_none());

    // The wait starts at the first look after the failure: a homeserver that is down must not
    // be asked on every frame.
    let MarkRead::Wait(due) = subject.mark_read(Millis(6_000)) else {
        panic!("the retry waits after a failure");
    };
    assert_eq!(due, Millis(7_000));
    assert!(matches!(
        subject.mark_read(Millis(6_999)),
        MarkRead::Wait(_)
    ));
    assert_eq!(subject.receipts_sent(&room), 0);

    let MarkRead::Send(second) = subject.mark_read(Millis(7_000)) else {
        panic!("the failed receipt is sent again once the wait is over");
    };
    block_on(second);
    let vm = subject.timeline().snapshot();
    assert!(!vm.receipt_failed);
    assert_eq!(
        vm.read_up_to
            .as_ref()
            .map(|event| event.as_str().to_owned()),
        Some(format!("${room}-n1"))
    );
    assert!(matches!(
        subject.mark_read(Millis(99_000)),
        MarkRead::Nothing
    ));
    assert_eq!(subject.receipts_sent(&room), 1);
}

#[test]
fn older_history_is_not_asked_for_before_the_room_has_loaded() {
    let core = fake_core(&fake_client());
    core.show_room(Some("!r:example.org"));
    assert!(core.load_older().is_none(), "asked before the first reset");

    core.timeline_service().apply_batch(batch(
        "!r:example.org",
        vec![ListDiff::Reset { values: Vec::new() }],
    ));

    assert!(core.load_older().is_some());
}

#[test]
fn showing_the_same_room_again_starts_its_history_afresh() {
    let subject = Fake::new();
    let room = subject.open_room(&["three"], &["one", "two"]);
    subject.show_room(Some(&room));
    subject.pump();
    let loading = subject.load_older().expect("history can be asked for");
    block_on(loading);
    subject.pump();
    assert!(subject.timeline().snapshot().at_start);

    subject.show_room(Some(&room));

    let vm = subject.timeline().snapshot();
    assert!(!vm.at_start && !vm.loading_older && vm.rows.is_empty());
}

#[test]
fn a_finished_page_of_older_history_is_shown_with_the_news_that_it_finished() {
    let subject = Fake::new();
    let room = subject.open_room(&["three"], &["one", "two"]);
    subject.show_room(Some(&room));
    subject.pump();
    let loading = subject.load_older().expect("history can be asked for");

    block_on(loading);

    // No pump between: a GUI that reads the snapshot as the load finishes must see the
    // page, or it takes "at the start" to mean the rows it has are all there is.
    let vm = subject.timeline().snapshot();
    assert!(vm.at_start && !vm.loading_older);
    assert_eq!(
        item_ids(&subject.core),
        [
            format!("{room}-o0"),
            format!("{room}-o1"),
            format!("{room}-n0")
        ]
    );
}

fn open_with_powers(redact_others: bool) -> Vec<photon_api::timeline::TimelineRow> {
    let client = fake_client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    let room = "!powers:example.org";
    let mut summary = room_summary(room);
    summary.powers.redact_others = redact_others;
    let _ = client.with_room(summary, vec![message_from_other("m", "hello")]);
    block_on(core.start_room_list(&session)).expect("the room list opens");
    core.poll_room_list(&session);
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.show_room(Some(room));
    core.pump();
    core.timeline().snapshot().rows.to_vec()
}

#[test]
fn a_moderated_room_offers_delete_on_other_peoples_messages() {
    let rows = open_with_powers(true);
    assert_eq!(rows.len(), 1);
    assert!(rows.iter().all(|row| row.redact.is_some()));
}

#[test]
fn an_ordinary_room_does_not_offer_delete_on_other_peoples_messages() {
    let rows = open_with_powers(false);
    assert_eq!(rows.len(), 1);
    assert!(rows.iter().all(|row| row.redact.is_none()));
}

/// A fake core with a room whose message `$t-root` starts a thread with one reply, shown.
fn showing_a_thread() -> (Fake, photon_api::EventId) {
    let fake = Fake::new();
    let shown = fake.open_room_with_thread("plans?", &["friday"]);
    fake.core.show_room(Some(&shown));
    fake.core.pump();
    let root = fake
        .core
        .timeline()
        .snapshot()
        .rows
        .iter()
        .find_map(|row| row.thread.as_ref().map(|link| link.root.clone()))
        .expect("the root links to its thread");
    (fake, root)
}

#[test]
fn a_thread_open_that_ends_after_the_thread_closed_records_nothing() {
    let (fake, root) = showing_a_thread();
    let session = fresh_signed_in(&fake.core);
    fake.refuse_next_thread();

    let opening = fake.core.open_thread(&session, &root);
    fake.core.close_thread();

    assert_eq!(
        block_on(opening),
        Err(photon_api::timeline::ThreadFailed::Failed)
    );
    let vm = fake.core.thread().snapshot();
    assert_eq!((&vm.root, vm.failure, vm.loading), (&None, None, false));
}

#[test]
fn a_thread_waits_for_its_rows_from_the_client() {
    let (fake, root) = showing_a_thread();
    let session = fresh_signed_in(&fake.core);

    block_on(fake.core.open_thread(&session, &root)).expect("the thread opens");
    assert!(fake.core.thread().snapshot().loading);
    assert!(fake.core.thread().snapshot().rows.is_empty());
    fake.core.pump();

    let vm = fake.core.thread().snapshot();
    assert!(!vm.loading);
    assert_eq!(vm.rows.len(), 2);
    assert_eq!(fake.core.thread_service().items().len(), 2);
}

#[test]
fn opening_another_thread_replaces_the_first() {
    let (fake, root) = showing_a_thread();
    let session = fresh_signed_in(&fake.core);
    block_on(fake.core.open_thread(&session, &root)).expect("the thread opens");
    fake.core.pump();
    let other = fake
        .core
        .parse_event_id("$elsewhere:example.org")
        .expect("an event id");

    let _ = block_on(fake.core.open_thread(&session, &other));

    let vm = fake.core.thread().snapshot();
    assert_eq!(vm.root, Some(other));
    assert!(vm.rows.is_empty());
}

#[test]
fn an_open_outlived_by_a_close_does_not_fail_the_next_thread() {
    let (fake, root) = showing_a_thread();
    let session = fresh_signed_in(&fake.core);
    fake.refuse_next_thread();
    let first = fake.core.open_thread(&session, &root);
    fake.core.close_thread();
    let _second = fake.core.open_thread(&session, &root);

    assert_eq!(
        block_on(first),
        Err(photon_api::timeline::ThreadFailed::Failed)
    );
    assert_eq!(fake.core.thread().snapshot().failure, None);
}

#[test]
fn a_moderated_room_offers_delete_on_other_peoples_messages_in_a_thread() {
    let client = fake_client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    let room = "!powers:example.org";
    let mut summary = room_summary(room);
    summary.powers.redact_others = true;
    let mut reply = message_from_other("r", "friday");
    if let ItemBody::Event(event) = &mut reply.body {
        event.thread_root = Some("$root".to_owned());
    }
    let _ = client.with_room(summary, vec![message_from_other("root", "plans?"), reply]);
    block_on(core.start_room_list(&session)).expect("the room list opens");
    core.poll_room_list(&session);
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.show_room(Some(room));
    core.pump();
    let thread_root = core.parse_event_id("$root").expect("an event id");

    block_on(core.open_thread(&session, &thread_root)).expect("the thread opens");
    core.pump();

    let rows = core.thread().snapshot().rows.to_vec();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.redact.is_some()));
}

#[test]
fn a_reason_goes_with_a_delete_and_a_blank_one_does_not() {
    for (typed, sent) in [("  wrong room ", Some("wrong room")), ("  ", None)] {
        let fake = Fake::new();
        let room = fake.open_room_with_own_message("oops");
        fake.show_room(Some(&room));
        let session = fake.signed_in();
        fake.pump();
        let vm = fake.timeline().snapshot();
        let row = vm
            .rows
            .iter()
            .find(|row| &*row.body == "oops")
            .expect("the own message is a row");
        let event = row.event_id.as_ref().expect("it was sent");
        let cap = row.redact.as_ref().expect("it may be deleted");
        fake.block_on(fake.redact(&session, event, cap, typed))
            .expect("deleted");
        assert_eq!(
            fake.client.delete_reasons(),
            [(event.to_string(), sent.map(ToOwned::to_owned))]
        );
    }
}

#[test]
fn a_deleted_message_whose_edits_stay_is_told_apart_from_one_that_stays() {
    let fake = Fake::new();
    let room = fake.open_room_with_own_message("oops");
    fake.show_room(Some(&room));
    let session = fake.signed_in();
    fake.pump();
    let vm = fake.timeline().snapshot();
    let row = vm.rows.iter().find(|row| &*row.body == "oops");
    let row = row.expect("the own message is a row");
    let event = row.event_id.as_ref().expect("it was sent");
    let cap = row.redact.as_ref().expect("it may be deleted");
    fake.client.keep_next_edits();
    assert_eq!(
        fake.block_on(fake.redact(&session, event, cap, "")),
        Err(photon_api::timeline::TimelineError::EditsLeft)
    );
}
