//! Going to one message through `JumpApi`: one that is loaded, an older one, one in another
//! room or a thread, and back to the newest.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::EventId;
use photon_api::Millis;
use photon_api::RoomId;
use photon_api::jump::JumpApi;
use photon_api::jump::JumpFailed;
use photon_api::jump::Past;
use photon_api::rooms::RoomOpenState;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::MarkRead;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::TimelineApi;
use photon_api::timeline::TimelineVm;
use photon_client::ItemBody;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use std::sync::Arc;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!room:example.org";
const OTHER: &str = "!other:example.org";

/// The message `$m{at}`, saying "message {at}".
fn message(at: usize) -> TimelineItem {
    message_from_other(&format!("m{at}"), &format!("message {at}"))
}

/// Ten messages in `ROOM`, of which a live timeline shows the last two; `OTHER` has two.
fn subject() -> (FakeCore, FakeClient, Session<SignedIn>) {
    let client = fake_client()
        .with_room(room_summary(ROOM), vec![message(8), message(9)])
        .with_history(ROOM, (0..8).map(message).collect())
        .with_room(
            room_summary(OTHER),
            vec![
                message_from_other("o0", "elsewhere"),
                message_from_other("o1", "elsewhere too"),
            ],
        );
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, client, session)
}

fn open(core: &FakeCore, session: &Session<SignedIn>, room: &str) {
    core.show_room(Some(room));
    block_on(core.open_room(session, RoomId::new(room))).expect("the room opens");
    core.pump();
}

fn vm(core: &FakeCore) -> Arc<TimelineVm> {
    core.pump();
    core.timeline().snapshot()
}

fn bodies(core: &FakeCore) -> Vec<String> {
    vm(core)
        .rows
        .iter()
        .map(|row| row.body.to_string())
        .collect()
}

fn messages(at: std::ops::RangeInclusive<usize>) -> Vec<String> {
    at.map(|at| format!("message {at}")).collect()
}

fn show(core: &FakeCore, session: &Session<SignedIn>, room: &str, event: &str) -> Result<(), JumpFailed> {
    block_on(core.show_message(session, RoomId::new(room), &EventId::new(event)))
}

/// The message last gone to, and the root it is under.
fn jumped(core: &FakeCore) -> Option<(String, Option<String>)> {
    vm(core).jump.as_ref().map(|jump| {
        (
            jump.event.to_string(),
            jump.thread.as_ref().map(ToString::to_string),
        )
    })
}

#[test]
fn a_loaded_message_is_pointed_at_and_nothing_is_asked_of_the_client() {
    let (core, _, session) = subject();
    open(&core, &session, ROOM);
    core.port().take_requests();

    show(&core, &session, ROOM, "$m8").expect("the message is there");

    assert_eq!(jumped(&core), Some(("$m8".to_owned(), None)));
    assert_eq!(vm(&core).past, None, "the timeline left the present");
    assert!(core.port().take_requests().is_empty());
}

#[test]
fn going_to_the_same_message_again_is_a_new_jump() {
    let (core, _, session) = subject();
    open(&core, &session, ROOM);
    let seq = |core: &FakeCore| vm(core).jump.as_ref().map(|jump| jump.seq);
    show(&core, &session, ROOM, "$m8").expect("the message is there");
    let first = seq(&core);

    show(&core, &session, ROOM, "$m8").expect("the message is there");

    assert!(seq(&core) > first);
}

#[test]
fn an_older_message_opens_the_room_around_it() {
    let (core, _, session) = subject();
    open(&core, &session, ROOM);

    show(&core, &session, ROOM, "$m4").expect("the message is found");

    assert_eq!(bodies(&core), messages(2..=6));
    let vm = vm(&core);
    assert_eq!(vm.past, Some(Past::default()));
    assert!(!vm.finding, "still looking");
    assert_eq!(jumped(&core), Some(("$m4".to_owned(), None)));
}

#[test]
fn the_rows_stay_until_the_older_part_is_there() {
    let (core, _, session) = subject();
    open(&core, &session, ROOM);

    let finding = core.show_message(&session, RoomId::new(ROOM), &EventId::new("$m4"));

    assert_eq!(bodies(&core), messages(8..=9));
    assert!(vm(&core).finding);
    block_on(finding).expect("the message is found");
    assert_eq!(bodies(&core), messages(2..=6));
}

#[test]
fn a_message_that_is_not_found_leaves_the_room_as_it_was() {
    let (core, _, session) = subject();
    open(&core, &session, ROOM);

    let shown = show(&core, &session, ROOM, "$nowhere");

    assert_eq!(shown, Err(JumpFailed::NotFound));
    assert_eq!(bodies(&core), messages(8..=9));
    let vm = vm(&core);
    assert_eq!((vm.past, vm.finding, vm.jump.is_some()), (None, false, false));
}

#[test]
fn a_message_in_another_room_opens_that_room_at_it() {
    let (core, _, session) = subject();
    open(&core, &session, OTHER);

    show(&core, &session, ROOM, "$m4").expect("the message is found");

    assert_eq!(bodies(&core), messages(2..=6));
    assert_eq!(vm(&core).room, Some(RoomId::new(ROOM)));
    assert_eq!(
        core.rooms().snapshot().open,
        RoomOpenState::Open {
            room: RoomId::new(ROOM)
        }
    );
}

#[test]
fn another_room_opens_at_its_newest_when_the_message_is_not_found() {
    let (core, _, session) = subject();
    open(&core, &session, OTHER);

    let shown = show(&core, &session, ROOM, "$nowhere");

    assert_eq!(shown, Err(JumpFailed::NotFound));
    assert_eq!(bodies(&core), messages(8..=9));
    assert_eq!(vm(&core).past, None);
}

#[test]
fn older_and_newer_messages_load_around_the_one_shown() {
    let (core, _, session) = subject();
    show(&core, &session, ROOM, "$m4").expect("the message is found");
    core.pump();

    block_on(core.load_older().expect("there is more above"));
    assert_eq!(bodies(&core), messages(0..=6));
    assert!(vm(&core).at_start);

    let loading = core.load_newer().expect("there is more below");
    assert_eq!(vm(&core).past, Some(Past { loading: true, failed: false }));
    assert!(core.load_newer().is_none(), "asked twice at once");
    block_on(loading);
    assert_eq!(bodies(&core), messages(0..=8));
    assert_eq!(vm(&core).past, Some(Past::default()));
}

#[test]
fn reaching_the_newest_message_makes_the_timeline_live() {
    let (core, _, session) = subject();
    show(&core, &session, ROOM, "$m6").expect("the message is found");
    core.pump();
    assert_eq!(bodies(&core), messages(4..=8));

    block_on(core.load_newer().expect("there is more below"));

    assert_eq!(vm(&core).past, None);
    core.port().deliver(ROOM, message(10));
    assert_eq!(bodies(&core).last().map(String::as_str), Some("message 10"));
}

#[test]
fn newer_messages_that_do_not_load_can_be_asked_for_again() {
    let (core, client, session) = subject();
    show(&core, &session, ROOM, "$m4").expect("the message is found");
    core.pump();
    client.fail_next(Operation::PaginateForward, "offline");

    block_on(core.load_newer().expect("there is more below"));
    assert_eq!(vm(&core).past, Some(Past { loading: false, failed: true }));

    block_on(core.load_newer().expect("it can be asked for again"));
    assert_eq!(bodies(&core), messages(2..=8));
}

#[test]
fn going_back_shows_the_newest_messages() {
    let (core, _, session) = subject();
    open(&core, &session, ROOM);
    assert!(core.show_latest(&session).is_none(), "already there");
    show(&core, &session, ROOM, "$m4").expect("the message is found");
    core.pump();

    let going = core.show_latest(&session).expect("there is a way back");
    assert!(core.show_latest(&session).is_none(), "asked twice at once");
    block_on(going);

    assert_eq!(bodies(&core), messages(8..=9));
    let vm = vm(&core);
    assert_eq!((vm.past, vm.jump.is_some()), (None, false));
}

#[test]
fn going_back_that_fails_stays_and_can_be_asked_again() {
    let (core, client, session) = subject();
    show(&core, &session, ROOM, "$m4").expect("the message is found");
    core.pump();
    client.fail_next(Operation::OpenTimeline, "offline");

    block_on(core.show_latest(&session).expect("there is a way back"));

    assert_eq!(bodies(&core), messages(2..=6));
    assert_eq!(vm(&core).past, Some(Past { loading: false, failed: true }));
    assert!(core.show_latest(&session).is_some());
}

#[test]
fn nothing_is_marked_read_while_an_older_part_shows() {
    let (core, _, session) = subject();
    show(&core, &session, ROOM, "$m4").expect("the message is found");
    core.pump();
    assert!(matches!(core.mark_read(Millis(0)), MarkRead::Nothing));
    assert_eq!(core.timeline_service().reading(), None);

    block_on(core.show_latest(&session).expect("there is a way back"));
    core.pump();

    assert!(matches!(core.mark_read(Millis(0)), MarkRead::Send(_)));
    assert_eq!(core.timeline_service().reading().as_deref(), Some(ROOM));
}

#[test]
fn a_room_opened_meanwhile_wins_over_the_message() {
    let (core, _, session) = subject();
    open(&core, &session, ROOM);
    let finding = core.show_message(&session, RoomId::new(ROOM), &EventId::new("$m4"));

    core.show_room(Some(OTHER));
    let shown = block_on(finding);
    block_on(core.open_room(&session, RoomId::new(OTHER))).expect("the room opens");

    assert_eq!(shown, Err(JumpFailed::Superseded));
    assert_eq!(bodies(&core), ["elsewhere", "elsewhere too"]);
    assert_eq!(vm(&core).jump, None);
}

#[test]
fn a_message_in_a_thread_shows_its_root_and_opens_the_thread() {
    let (_, client, _) = subject();
    let mut reply = message_from_other("reply", "in the thread");
    if let ItemBody::Event(event) = &mut reply.body {
        event.thread_root = Some("$m3".to_owned());
    }
    let mut history: Vec<_> = (0..8).map(message).collect();
    history.push(reply);
    let client = client.with_history(ROOM, history);
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);

    show(&core, &session, ROOM, "$reply").expect("the message is found");

    assert_eq!(bodies(&core), messages(1..=5));
    assert_eq!(
        jumped(&core),
        Some(("$reply".to_owned(), Some("$m3".to_owned())))
    );
    let thread = core.thread().snapshot();
    assert_eq!(thread.root, Some(EventId::new("$m3")));
}

#[test]
fn a_notification_leads_to_its_message_or_its_mention() {
    let (core, client, _session) = subject();
    let room = RoomId::new(ROOM);
    let of = |kind| {
        core.notified_message(&room, kind)
            .map(|event| event.to_string())
    };
    assert_eq!(of(NotificationKind::Messages(1)), None, "nothing notified yet");

    client.set_notified(ROOM, false, "$m9");
    client.set_notified(ROOM, true, "$m3");

    assert_eq!(of(NotificationKind::Messages(2)).as_deref(), Some("$m9"));
    assert_eq!(of(NotificationKind::Mention).as_deref(), Some("$m3"));
    assert_eq!(of(NotificationKind::Call), None);
    assert_eq!(of(NotificationKind::Invite), None);
}

fn answer(core: &FakeCore, session: &Session<SignedIn>, reply: &str, to: &str) -> Result<(), JumpFailed> {
    let (reply, to) = (EventId::new(reply), EventId::new(to));
    block_on(core.show_answered(session, RoomId::new(ROOM), &reply, &to))
}

/// Go back to a reply; whether there was one.
fn back(core: &FakeCore, session: &Session<SignedIn>) -> bool {
    core.back_to_reply(session)
        .is_some_and(|going| block_on(going).is_ok())
}

#[test]
fn from_an_answered_message_the_way_leads_back_through_each_reply() {
    let (core, _, session) = subject();
    open(&core, &session, ROOM);
    assert!(!vm(&core).back);
    assert!(!back(&core, &session));

    answer(&core, &session, "$m9", "$m5").expect("the message is found");
    answer(&core, &session, "$m5", "$m1").expect("the message is found");

    assert!(vm(&core).back);
    assert!(back(&core, &session));
    assert_eq!(jumped(&core), Some(("$m5".to_owned(), None)));
    assert!(vm(&core).back, "the first reply is forgotten");
    assert!(back(&core, &session));
    assert_eq!(jumped(&core), Some(("$m9".to_owned(), None)));
    assert!(!vm(&core).back);
}

#[test]
fn going_anywhere_else_forgets_the_way_back() {
    let (core, _, session) = subject();
    open(&core, &session, ROOM);
    let leave = || answer(&core, &session, "$m9", "$m4").expect("the message is found");

    leave();
    show(&core, &session, ROOM, "$m2").expect("the message is found");
    assert!(!vm(&core).back, "after another message");

    leave();
    block_on(core.show_latest(&session).expect("the room is in the past"));
    assert!(!vm(&core).back, "after the newest messages");

    leave();
    open(&core, &session, OTHER);
    assert!(!vm(&core).back, "in another room");
}

#[test]
fn an_answered_message_that_is_gone_leaves_no_way_back() {
    let (core, _, session) = subject();
    open(&core, &session, ROOM);
    assert_eq!(
        answer(&core, &session, "$m9", "$gone"),
        Err(JumpFailed::NotFound)
    );
    assert!(!vm(&core).back);
}

/// Go back to where `room` was left: `None` when there is nowhere to go.
fn resume(core: &FakeCore, session: &Session<SignedIn>, room: &str) -> Option<Result<(), JumpFailed>> {
    core.back_to_place(session, &RoomId::new(room)).map(block_on)
}

#[test]
fn a_room_opens_again_where_it_was_left() {
    let (core, _client, session) = subject();
    open(&core, &session, ROOM);
    let (room, left) = (RoomId::new(ROOM), EventId::new("$m4"));
    core.leave_at(&room, Some(&left));
    open(&core, &session, OTHER);
    assert_eq!(resume(&core, &session, OTHER), None, "that room was never left");

    open(&core, &session, ROOM);
    assert_eq!(resume(&core, &session, ROOM), Some(Ok(())));

    let vm = vm(&core);
    let jump = vm.jump.as_ref().expect("it goes to the message");
    assert_eq!(jump.event, left);
    assert!(jump.resumed, "the message is lit as one the user looked for");
    assert!(bodies(&core).contains(&"message 4".to_owned()));
    assert_eq!(resume(&core, &session, ROOM), None, "it goes back once");
}

#[test]
fn a_room_left_at_its_newest_messages_opens_there() {
    let (core, _client, session) = subject();
    open(&core, &session, ROOM);
    let room = RoomId::new(ROOM);
    core.leave_at(&room, Some(&EventId::new("$m4")));
    core.leave_at(&room, None);
    assert_eq!(resume(&core, &session, ROOM), None);
}

#[test]
fn a_place_that_is_gone_leaves_the_newest_messages() {
    let (core, _client, session) = subject();
    open(&core, &session, ROOM);
    core.leave_at(&RoomId::new(ROOM), Some(&EventId::new("$gone")));
    assert_eq!(resume(&core, &session, ROOM), Some(Err(JumpFailed::NotFound)));
    assert_eq!(bodies(&core), messages(8..=9));
}
