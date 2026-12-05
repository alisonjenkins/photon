#![allow(
    unused_imports,
    reason = "each module takes what it needs from the shared set"
)]
use crate::basics::*;
use crate::composer::*;
use crate::focus::*;
use crate::read_receipts::*;
use crate::shortcuts::*;
use crate::sign_in_form::*;
use crate::sso::*;
use crate::support::*;
use crate::threads::*;
use crate::timeline_rows::*;
use crate::timeline_sending::*;

// ---- older history ---------------------------------------------------------------------

/// General has three older messages before its two newest. The fake reveals two per page.
pub fn with_history() -> FakeClient {
    chatty().with_history(
        "!a:example.org",
        vec![
            message("h1", "dave", "first"),
            message("h2", "dave", "second"),
            message("h3", "dave", "third"),
        ],
    )
}

pub fn load_older(app: &mut App, room_id: &str) {
    app.world_mut().write_message(LoadOlderRequested {
        room_id: room_id.to_owned(),
    });
    app.update();
    assert!(run_until(app, |w| !w.resource::<HistoryState>().loading));
}

#[test]
pub fn loading_older_history_puts_it_before_the_timeline_until_the_start() {
    let mut app = signed_in_app(&with_history());
    open(&mut app, "!a:example.org");

    load_older(&mut app, "!a:example.org");
    assert!(run_until(&mut app, |w| w
        .resource::<TimelineState>()
        .items
        .len()
        == 4));
    assert_eq!(bodies(&app), ["second", "third", "hello", "hi"]);
    assert!(!app.world().resource::<HistoryState>().reached_start);

    load_older(&mut app, "!a:example.org");
    assert!(run_until(&mut app, |w| w
        .resource::<TimelineState>()
        .items
        .len()
        == 5));
    assert_eq!(bodies(&app), ["first", "second", "third", "hello", "hi"]);
    assert!(app.world().resource::<HistoryState>().reached_start);
}

#[test]
pub fn nothing_more_is_asked_for_once_the_start_is_reached() {
    let client = with_history();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");
    load_older(&mut app, "!a:example.org");
    load_older(&mut app, "!a:example.org");
    assert!(app.world().resource::<HistoryState>().reached_start);
    client.fail_always(Operation::PaginateBack, "should not be asked");

    load_older(&mut app, "!a:example.org");

    assert!(app.world().resource::<HistoryState>().error.is_none());
}

#[test]
pub fn a_request_for_a_room_that_is_not_open_is_ignored() {
    let client = with_history();
    let mut app = signed_in_app(&client);
    open(&mut app, "!b:example.org");
    client.fail_always(Operation::PaginateBack, "should not be asked");

    load_older(&mut app, "!a:example.org");

    assert!(app.world().resource::<HistoryState>().error.is_none());
    assert_eq!(bodies(&app), ["shipped"]);
}

#[test]
pub fn older_history_that_fails_to_load_is_shown_as_text_and_can_be_retried() {
    let client = with_history();
    let mut app = signed_in_app(&client);
    open(&mut app, "!a:example.org");
    client.fail_next(Operation::PaginateBack, "secret-internal-detail");

    load_older(&mut app, "!a:example.org");
    assert_eq!(
        app.world()
            .resource::<HistoryState>()
            .error
            .as_ref()
            .map(ToString::to_string)
            .as_deref(),
        Some("Loading older messages failed. The log has details.")
    );
    assert_eq!(bodies(&app), ["hello", "hi"]);

    load_older(&mut app, "!a:example.org");
    assert!(app.world().resource::<HistoryState>().error.is_none());
    assert!(run_until(&mut app, |w| w
        .resource::<TimelineState>()
        .items
        .len()
        == 4));
}

/// At startup the timeline view is empty, so "near the top", while the room is still opening.
/// A request then used to reach the client before it had a timeline, fail as an unknown room,
/// and not be asked again until the reader scrolled: the room showed only what the next sync
/// brought, many seconds later.
#[test]
pub fn older_history_waits_for_the_room_to_open_and_is_then_asked_for() {
    let client = with_history();
    let mut app = signed_in_app(&client);
    *app.world_mut().resource_mut::<TimelineState>() = TimelineState {
        room_id: Some("!a:example.org".to_owned()),
        ..TimelineState::default()
    };
    *app.world_mut().resource_mut::<RoomOpenState>() = RoomOpenState::Opening {
        room_id: "!a:example.org".to_owned(),
    };
    app.update();
    client.fail_always(Operation::PaginateBack, "not open yet");

    load_older(&mut app, "!a:example.org");
    let history = app.world().resource::<HistoryState>();
    assert!(history.error.is_none(), "asked before the room was open");
    assert_eq!(history.room_id, None);

    *app.world_mut().resource_mut::<RoomOpenState>() =
        RoomOpenState::Open(elementium_app::client_port::OpenedRoom {
            room_id: "!a:example.org".to_owned(),
        });
    app.update();
    assert_eq!(
        app.world().resource::<HistoryState>().room_id.as_deref(),
        Some("!a:example.org")
    );
    load_older(&mut app, "!a:example.org");
    assert!(
        app.world().resource::<HistoryState>().error.is_some(),
        "the request reaches the client once the room is open"
    );
}

#[test]
pub fn opening_another_room_starts_its_history_afresh() {
    let mut app = signed_in_app(&with_history());
    open(&mut app, "!a:example.org");
    load_older(&mut app, "!a:example.org");
    load_older(&mut app, "!a:example.org");
    assert!(app.world().resource::<HistoryState>().reached_start);

    open(&mut app, "!b:example.org");

    let history = app.world().resource::<HistoryState>();
    assert!(!history.reached_start);
    assert!(!history.loading);
}
