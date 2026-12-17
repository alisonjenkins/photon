#![allow(
    unused_imports,
    reason = "each module takes what it needs from the shared set"
)]
use crate::composer::*;
use crate::focus::*;
use crate::older_history::*;
use crate::read_receipts::*;
use crate::shortcuts::*;
use crate::sign_in_form::*;
use crate::sso::*;
use crate::support::*;
use crate::threads::*;
use crate::timeline_rows::*;
use crate::timeline_sending::*;

#[test]
pub fn sign_in_shows_the_rooms() {
    let mut app = app_over(&fake());
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(sign_in_request(USER, PASSWORD));
    })
    .expect("the bridge resources");

    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));

    let world = app.world();
    assert!(
        world
            .resource::<SessionShown>()
            .vm()
            .user
            .as_ref()
            .is_some_and(|account| account.user_id.as_str() == USER)
    );
    let rooms = world.resource::<BevyFrontend>().shown_rooms().rows();
    let names: Vec<_> = rooms.iter().map(|r| &*r.name).collect();
    assert_eq!(names, ["General", "Releases"]);
    assert_eq!(rooms[1].unread, UnreadBadge::Count(3));
}

#[test]
pub fn a_session_the_homeserver_ends_returns_to_sign_in_with_the_reason() {
    let client = fake();
    let mut app = signed_in_app(&client);

    client.end_session();

    assert!(run_until(&mut app, |w| w
        .resource::<SessionShown>()
        .is_signed_out()));
    let world = app.world();
    assert!(matches!(
        world.resource::<SignInError>().0,
        Some(photon_api::session::SessionFailure::SessionEnded)
    ));
    assert!(
        world
            .resource::<BevyFrontend>()
            .shown_rooms()
            .rows()
            .is_empty()
    );
    assert!(
        !world
            .resource::<BevyFrontend>()
            .shown_rooms()
            .state()
            .loaded
    );
}

#[test]
pub fn restoring_with_nothing_saved_says_so() {
    let mut app = app_over(&fake());

    SessionControl::apply(app.world_mut(), |control| {
        control.restore();
    })
    .expect("the bridge resources");

    // Restore failing is not a sign-in failure the user caused; it still reads as text.
    assert!(run_until(&mut app, |w| w
        .resource::<SignInError>()
        .0
        .is_some()));
    let shown = app
        .world()
        .resource::<SignInError>()
        .0
        .as_ref()
        .map(ToString::to_string);
    assert_eq!(
        shown.as_deref(),
        Some("There is no saved session. Sign in with your password.")
    );
}

#[test]
pub fn selecting_a_room_sends_the_open_request_to_the_client() {
    let mut app = signed_in_app(&fake());

    app.world_mut().write_message(RoomNav::Down);
    app.world_mut().write_message(RoomNav::Down);
    app.update();
    assert_eq!(
        app.world().resource::<RoomSelection>().room_id.as_deref(),
        Some("!b:example.org")
    );
    app.world_mut().write_message(RoomNav::Activate);

    assert!(run_until(&mut app, |w| {
        matches!(w.resource::<RoomOpenState>(), RoomOpenState::Open(_))
    }));
    assert!(matches!(
        app.world().resource::<RoomOpenState>(),
        RoomOpenState::Open(opened) if opened.room_id == "!b:example.org"
    ));
}

#[test]
pub fn a_room_the_client_refuses_to_open_is_shown_as_text() {
    let client = fake();
    let mut app = signed_in_app(&client);
    client.fail_next(Operation::OpenTimeline, "boom");

    app.world_mut().write_message(OpenRoomRequested {
        room_id: "!a:example.org".to_owned(),
    });

    assert!(run_until(&mut app, |w| {
        matches!(w.resource::<RoomOpenState>(), RoomOpenState::Failed { .. })
    }));
    let RoomOpenState::Failed { room_id, error } = app.world().resource::<RoomOpenState>() else {
        panic!("expected a failure");
    };
    assert_eq!(room_id, "!a:example.org");
    assert_eq!(
        error.to_string(),
        "Opening the room failed. The log has details."
    );
}

#[test]
pub fn activating_with_nothing_selected_opens_nothing() {
    let mut app = signed_in_app(&fake());

    app.world_mut().write_message(RoomNav::Activate);
    for _ in 0..10 {
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }

    assert!(matches!(
        app.world().resource::<RoomOpenState>(),
        RoomOpenState::Idle
    ));
}

#[test]
pub fn arrow_keys_and_enter_drive_the_list() {
    let mut app = signed_in_app(&fake());
    app.init_resource::<ButtonInput<KeyCode>>();

    for key in [KeyCode::ArrowDown, KeyCode::Enter] {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(key);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
    }

    assert!(run_until(&mut app, |w| {
        matches!(w.resource::<RoomOpenState>(), RoomOpenState::Open(_))
    }));
    assert!(matches!(
        app.world().resource::<RoomOpenState>(),
        RoomOpenState::Open(opened) if opened.room_id == "!a:example.org"
    ));
}

#[test]
pub fn navigation_stops_at_the_ends_and_follows_the_room_not_the_row() {
    let rooms = [
        row(&room("!a", "A", 0)),
        row(&room("!b", "B", 0)),
        row(&room("!c", "C", 0)),
    ];
    let id = |nav, from| moved_to(&rooms, from, nav).map(|r| r.id.as_str());

    assert_eq!(id(RoomNav::Down, None), Some("!a"));
    assert_eq!(id(RoomNav::Up, None), Some("!c"));
    assert_eq!(id(RoomNav::Down, Some("!b")), Some("!c"));
    assert_eq!(id(RoomNav::Down, Some("!c")), Some("!c"));
    assert_eq!(id(RoomNav::Up, Some("!a")), Some("!a"));
    assert_eq!(id(RoomNav::First, Some("!c")), Some("!a"));
    assert_eq!(id(RoomNav::Last, Some("!a")), Some("!c"));
    assert_eq!(id(RoomNav::Activate, Some("!a")), None);
    assert_eq!(
        moved_to::<photon_api::rooms::RoomRow>(&[], None, RoomNav::Down),
        None
    );
    // A selection that is no longer in the list starts over.
    assert_eq!(id(RoomNav::Down, Some("!gone")), Some("!a"));
}

#[test]
pub fn a_row_shows_the_name_and_the_unread_count() {
    let mut mentioned = room("!m", "Ops", 2);
    mentioned.unread.highlights = 1;

    assert_eq!(row_label(&row(&room("!a", "General", 0))), "General");
    assert_eq!(
        row_label(&row(&room("!b", "Releases", 3))),
        "Releases  (3 unread)"
    );
    assert_eq!(row_label(&row(&mentioned)), "Ops  (2 unread, mentioned)");
}

#[test]
pub fn a_room_in_a_call_lists_who_is_in_it_by_name_or_handle() {
    let mut calling = room("!c", "Hangout", 0);
    calling.call = vec![
        CallMember {
            user_id: "@ada:example.org".to_owned(),
            display_name: Some("Ada".to_owned()),
            avatar: None,
        },
        CallMember {
            user_id: "@grace:example.org".to_owned(),
            display_name: None,
            avatar: None,
        },
    ];

    assert_eq!(call_names(&row(&calling)), ["Ada", "grace"]);
    assert!(call_names(&row(&room("!q", "Quiet", 0))).is_empty());
}
