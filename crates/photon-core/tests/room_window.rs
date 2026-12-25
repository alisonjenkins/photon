//! A room kept in a window of its own while the main window shows another.

#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::EventId;
use photon_api::Millis;
use photon_api::RoomId;
use photon_api::leave::LeaveApi;
use photon_api::room_window::RoomWindowApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::MarkRead;
use photon_api::timeline::MessageStyle;
use photon_api::timeline::OutgoingMessage;
use photon_api::timeline::TimelineApi;
use photon_api::timeline::TimelineError;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!r:example.org";
const OTHER: &str = "!o:example.org";

fn message(body: &str) -> OutgoingMessage {
    OutgoingMessage {
        body: body.to_owned(),
        thread_root: None,
        in_reply_to: None,
        mentions: Vec::new(),
        style: MessageStyle::Plain,
    }
}

/// `ROOM` is open, and `OTHER` is there to open next.
fn in_a_room() -> (FakeCore, Session<SignedIn>) {
    let client = fake_client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    let _ = client
        .with_room(
            room_summary(ROOM),
            vec![message_from_other("a", "hello"), message_from_other("b", "there")],
        )
        .with_room(room_summary(OTHER), vec![message_from_other("o", "elsewhere")]);
    block_on(core.start_room_list(&session)).expect("the room list opens");
    core.poll_room_list(&session);
    show(&core, ROOM);
    (core, session)
}

fn show(core: &FakeCore, room: &str) {
    core.show_room(Some(room));
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.pump();
}

fn kept(core: &FakeCore) -> Vec<String> {
    let rows = core.kept_room().snapshot().rows.to_vec();
    rows.iter().map(|row| row.body.to_string()).collect()
}

#[test]
fn a_kept_room_leaves_the_main_window_and_stays_when_another_opens() {
    let (core, _) = in_a_room();

    assert!(core.keep_open_room());

    assert_eq!(core.timeline().snapshot().room, None);
    show(&core, OTHER);
    assert_eq!(core.kept_room().snapshot().room, Some(RoomId::new(ROOM)));
    assert_eq!(kept(&core), ["hello", "there"]);
    assert_eq!(core.timeline().snapshot().room, Some(RoomId::new(OTHER)));
}

#[test]
fn a_message_reaches_the_kept_room_and_not_the_open_one() {
    let (core, session) = in_a_room();
    assert!(core.keep_open_room());
    show(&core, OTHER);

    block_on(core.send_to_kept_room(&session, message("from its window"))).expect("sends");
    core.pump();

    assert_eq!(kept(&core), ["hello", "there", "from its window"]);
    assert_eq!(core.kept_room().snapshot().outgoing.sent, 1);
    assert_eq!(core.timeline().snapshot().rows.len(), 1);
}

#[test]
fn a_message_of_the_kept_room_is_acted_on_from_another_room() {
    let (core, session) = in_a_room();
    assert!(core.keep_open_room());
    show(&core, OTHER);

    block_on(core.react(&session, &EventId::new("$a"), "👍")).expect("reacts");
    core.pump();

    let rows = core.kept_room().snapshot().rows.to_vec();
    let reactions: Vec<_> = rows.iter().map(|row| row.reactions.len()).collect();
    assert_eq!(reactions, [1, 0]);
}

/// The room open twice shows a message in both windows.
#[test]
fn the_kept_room_can_be_open_in_the_main_window_too() {
    let (core, session) = in_a_room();
    assert!(core.keep_open_room());
    show(&core, ROOM);

    block_on(core.send(&session, message("both"))).expect("sends");
    core.pump();

    assert_eq!(kept(&core), ["hello", "there", "both"]);
    assert_eq!(core.timeline().snapshot().rows.len(), 3);
}

#[test]
fn older_messages_come_into_the_kept_room() {
    let (core, _) = in_a_room();
    let older = vec![message_from_other("x", "long ago")];
    let _ = core.port().client().clone().with_history(ROOM, older);
    assert!(core.keep_open_room());
    show(&core, OTHER);

    block_on(core.load_older_in_kept_room().expect("there may be more"));

    assert_eq!(kept(&core), ["long ago", "hello", "there"]);
    assert!(!core.kept_room().snapshot().loading_older);
}

#[test]
fn the_kept_room_is_marked_read_on_its_own() {
    let (core, _) = in_a_room();
    assert!(core.keep_open_room());
    show(&core, OTHER);

    let MarkRead::Send(sending) = core.mark_kept_room_read(Millis(0)) else {
        panic!("nothing to mark read");
    };
    block_on(sending);

    let read = core.kept_room().snapshot().read_up_to.clone();
    assert_eq!(read, Some(EventId::new("$b")));
    assert_eq!(core.timeline().snapshot().read_up_to, None);
    assert!(matches!(core.mark_kept_room_read(Millis(1)), MarkRead::Nothing));
}

#[test]
fn a_room_still_loading_is_not_kept() {
    let (core, _) = in_a_room();
    core.show_room(Some(OTHER));

    assert!(!core.keep_open_room());

    assert_eq!(core.timeline().snapshot().room, Some(RoomId::new(OTHER)));
    assert_eq!(core.kept_room().snapshot().room, None);
}

#[test]
fn letting_go_of_the_room_ends_it() {
    let (core, session) = in_a_room();
    assert!(core.keep_open_room());

    core.let_go_of_room();

    assert_eq!(core.kept_room().snapshot().room, None);
    let sent = block_on(core.send_to_kept_room(&session, message("too late")));
    assert_eq!(sent, Err(TimelineError::NoRoomOpen));
}

#[test]
fn leaving_the_kept_room_ends_it() {
    let (core, session) = in_a_room();
    assert!(core.keep_open_room());

    let check = core.ask_leave(&session, RoomId::new(ROOM));
    block_on(check.expect("the card opens"));
    block_on(core.confirm_leave(&session).expect("asked")).expect("leaves");

    assert_eq!(core.kept_room().snapshot().room, None);
}
