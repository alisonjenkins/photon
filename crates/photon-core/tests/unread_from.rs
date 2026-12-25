//! Marking the open room unread from one of its messages, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::EventId;
use photon_api::Millis;
use photon_api::RoomId;
use photon_api::room_menu::RoomMenuApi;
use photon_api::rooms::RoomsApi;
use photon_api::rooms::UnreadBadge;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::MarkRead;
use photon_api::timeline::TimelineApi;
use photon_api::unread_from::UnreadFromApi;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::room_summary;
use support::signed_in_core;

const GAMES: &str = "!games:example.org";
const PLANS: &str = "!plans:example.org";

/// Games, with three messages, open and not marked read yet.
fn opened_games() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let messages = ["one", "two", "three"]
        .map(|id| message_from_other(id, id))
        .to_vec();
    let client = fake_client()
        .with_room(room_summary(GAMES), messages)
        .with_room(room_summary(PLANS), Vec::new());
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    open(&core, &session, GAMES);
    (core, session, client)
}

/// [`opened_games`], read to its end.
fn reading_games() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let games = opened_games();
    assert!(reads(&games.0), "an open room is not read");
    games
}

fn open(core: &FakeCore, session: &Session<SignedIn>, room: &str) {
    block_on(core.open_room(session, RoomId::new(room))).expect("opened");
    core.show_room(Some(room));
    core.pump();
}

/// Do as a GUI does when something changes in the room on screen; whether a receipt went out.
fn reads(core: &FakeCore) -> bool {
    match core.mark_read(Millis(0)) {
        MarkRead::Send(sending) => {
            block_on(sending);
            true
        }
        MarkRead::Nothing | MarkRead::Wait(_) => false,
    }
}

fn mark(core: &FakeCore, session: &Session<SignedIn>, event: &str) -> bool {
    let marking = core.mark_unread_from(session, &EventId::new(event));
    block_on(marking.expect("the message is on screen"))
}

/// The message under the "New messages" line, and how many are new.
fn line(core: &FakeCore) -> (Option<String>, usize) {
    let vm = core.timeline().snapshot();
    let first = vm.new_messages_line.as_ref();
    (first.map(ToString::to_string), vm.new_messages)
}

fn badge(core: &FakeCore, session: &Session<SignedIn>) -> UnreadBadge {
    core.poll_room_list(session);
    let rows = core.room_list().snapshot();
    let row = rows.iter().find(|row| row.id.as_str() == GAMES);
    row.expect("the room is listed").unread
}

#[test]
fn the_room_is_unread_from_the_message_now_and_when_it_is_next_opened() {
    let (core, session, client) = reading_games();
    assert!(mark(&core, &session, "$two"));
    assert_eq!(line(&core), (Some("$two".to_owned()), 2));
    assert_eq!(badge(&core, &session), UnreadBadge::Dot);

    open(&core, &session, PLANS);
    open(&core, &session, GAMES);
    assert_eq!(line(&core), (Some("$two".to_owned()), 2));
    assert!(reads(&core), "opening the room again does not read it");
    assert_eq!(badge(&core, &session), UnreadBadge::None);
    assert_eq!(client.unread_from(GAMES), None);
    assert_eq!(line(&core).1, 2, "the line went as the room was read");
}

#[test]
fn the_room_stays_unread_while_it_is_on_screen() {
    let (core, session, client) = opened_games();
    assert!(mark(&core, &session, "$two"));
    assert!(!reads(&core), "a message not read yet took the mark away");
    assert_eq!(client.receipts_sent(GAMES), 0);
}

#[test]
fn marking_the_room_read_by_hand_lets_it_be_read_again() {
    let (core, session, _client) = opened_games();
    assert!(mark(&core, &session, "$two"));
    core.open_room_menu(&RoomId::new(GAMES));
    block_on(core.mark_room_read(&session).expect("it asks"));
    assert_eq!(badge(&core, &session), UnreadBadge::None);
    assert!(reads(&core), "the room is still held unread");
}

#[test]
fn a_mark_the_homeserver_refuses_changes_nothing() {
    let (core, session, client) = reading_games();
    client.fail_next(Operation::MarkUnread, "no");
    assert!(!mark(&core, &session, "$two"));
    assert_eq!(line(&core), (None, 0));
    assert_eq!(badge(&core, &session), UnreadBadge::None);
}

#[test]
fn a_message_that_is_not_on_screen_is_refused() {
    let (core, session, client) = reading_games();
    let gone = EventId::new("$gone");
    assert!(core.mark_unread_from(&session, &gone).is_none());
    assert_eq!(client.unread_from(GAMES), None);
}
