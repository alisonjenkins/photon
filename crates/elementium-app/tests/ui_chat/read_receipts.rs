#![allow(
    unused_imports,
    reason = "each module takes what it needs from the shared set"
)]
use crate::basics::*;
use crate::composer::*;
use crate::focus::*;
use crate::older_history::*;
use crate::shortcuts::*;
use crate::sign_in_form::*;
use crate::sso::*;
use crate::support::*;
use crate::threads::*;
use crate::timeline_rows::*;
use crate::timeline_sending::*;

// ---- read receipts ----------------------------------------------------------------------------

pub fn unread_room() -> FakeClient {
    FakeClient::new().with_account(USER, PASSWORD).with_room(
        room("!a:example.org", "General", 4),
        vec![message("1", "alice", "hello"), message("2", "bob", "hi")],
    )
}

pub fn unread_of(app: &App, room_id: &str) -> u64 {
    app.world()
        .resource::<RoomsState>()
        .rooms
        .iter()
        .find(|room| room.room_id == room_id)
        .map_or(u64::MAX, |room| room.unread.notifications)
}

#[test]
pub fn opening_a_room_marks_it_read_once_and_clears_its_count() {
    let client = unread_room();
    let mut app = signed_in_app(&client);
    assert_eq!(unread_of(&app, "!a:example.org"), 4);

    open(&mut app, "!a:example.org");

    assert!(run_until(&mut app, |w| {
        w.resource::<RoomsState>()
            .rooms
            .iter()
            .any(|room| room.room_id == "!a:example.org" && room.unread.notifications == 0)
    }));
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(client.receipts_sent("!a:example.org"), 1);
    let receipts = app.world().resource::<ReadReceiptState>();
    assert_eq!(receipts.marked.as_deref(), Some("$2"));
    assert!(receipts.error.is_none());
}

#[test]
pub fn a_receipt_that_fails_is_kept_as_the_error_and_the_count_stays() {
    let client = unread_room();
    let mut app = signed_in_app(&client);
    client.fail_next(Operation::MarkRead, "homeserver unreachable");

    open(&mut app, "!a:example.org");

    assert!(run_until(&mut app, |w| {
        w.resource::<ReadReceiptState>().error.is_some()
    }));
    assert_eq!(unread_of(&app, "!a:example.org"), 4);
    assert_eq!(client.receipts_sent("!a:example.org"), 0);
}

#[test]
pub fn the_latest_event_to_mark_skips_messages_still_sending() {
    let mut sending = message("3", "tester1", "on my way");
    if let ItemBody::Event(event) = &mut sending.body {
        event.event_ref = EventRef::LocalEcho {
            transaction_id: "t1".to_owned(),
        };
    }
    let items = vec![message("1", "alice", "hello"), sending];

    assert_eq!(latest_remote_event(&items), Some("$1"));
    assert_eq!(latest_remote_event(&[]), None);
}

pub fn set_composer(app: &mut App, composer: Entity, text: &str) {
    let mut input = app
        .world_mut()
        .get_mut::<EditableText>(composer)
        .expect("a composer");
    input.clear();
    input.editor_mut().set_text(text);
}

#[test]
pub fn typing_in_the_composer_tells_the_room_and_clearing_it_stops() {
    let client = chatty();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");
    let composer = spawn_composer(&mut app, "");
    for _ in 0..5 {
        app.update();
    }
    assert_eq!(
        client.typing_sent("!a:example.org"),
        None,
        "an empty composer says nothing"
    );

    set_composer(&mut app, composer, "hel");
    assert!(run_until(&mut app, |_| client
        .typing_sent("!a:example.org")
        == Some(true)));

    set_composer(&mut app, composer, "");
    assert!(run_until(&mut app, |_| client
        .typing_sent("!a:example.org")
        == Some(false)));
}

#[test]
pub fn others_typing_in_the_open_room_shows_and_other_rooms_do_not() {
    let client = chatty();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");

    client.set_others_typing("!a:example.org", &["Alice"]);
    assert!(run_until(&mut app, |w| w.resource::<TypingState>().others
        == ["Alice"]));

    open(&mut app, "!b:example.org");
    assert!(run_until(&mut app, |w| w
        .resource::<TypingState>()
        .others
        .is_empty()));
    client.set_others_typing("!a:example.org", &["Bob"]);
    for _ in 0..5 {
        app.update();
    }
    assert!(
        app.world().resource::<TypingState>().others.is_empty(),
        "a room that is not open does not show"
    );
}

#[test]
pub fn typing_line_names_up_to_three_people() {
    let names = |list: &[&str]| list.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(typing_line(&[]), None);
    assert_eq!(
        typing_line(&names(&["Alice"])).as_deref(),
        Some("Alice is typing…")
    );
    assert_eq!(
        typing_line(&names(&["Alice", "Bob"])).as_deref(),
        Some("Alice and Bob are typing…")
    );
    assert_eq!(
        typing_line(&names(&["Alice", "Bob", "Carol"])).as_deref(),
        Some("Alice, Bob and Carol are typing…")
    );
    assert_eq!(
        typing_line(&names(&["Alice", "Bob", "Carol", "Dan", "Eve"])).as_deref(),
        Some("Alice, Bob and 3 others are typing…")
    );
}
