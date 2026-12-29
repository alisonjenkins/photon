//! The spaces rail and the People list, headless, against the client fake: the keyboard walks
//! the rail and the filtered list. Which rooms an entry shows, its badge and heading, and
//! the fall back to Home when a space leaves, are tested in `photon-core`.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use photon_client::fake::FakeClient;
use photon_client::{Membership, RoomKind, RoomSummary, UnreadCounts};
use photon_api::navigation::{NavigationApi, RailEntry};
use photon_bevy::client_bridge::{ClientHandle, SessionControl};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::room_list::{RoomNav, RoomSelection};

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";

fn summary(id: &str, name: &str, kind: RoomKind, unread: u64, highlights: u64) -> RoomSummary {
    RoomSummary {
        powers: photon_client::RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: name.to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts {
            messages: 0,
            notifications: unread,
            highlights,
        },
        membership: Membership::Joined,
        kind,
    }
}

fn space(id: &str, name: &str, children: &[&str]) -> RoomSummary {
    let children = children.iter().map(|c| (*c).to_owned()).collect();
    summary(id, name, RoomKind::Space { children }, 0, 0)
}

/// A workspace space holding a team room and a subspace with a design room; a lone room in
/// no space; and two direct messages.
fn rooms() -> Vec<RoomSummary> {
    vec![
        summary("!lone", "Lone", RoomKind::Room, 1, 0),
        space("!work", "Work", &["!team", "!sub"]),
        summary("!team", "Team", RoomKind::Room, 2, 1),
        space("!sub", "Design space", &["!design", "!work"]),
        summary("!design", "Design", RoomKind::Room, 4, 0),
        summary("!ana", "Ana", RoomKind::Direct, 3, 3),
        summary("!bo", "Bo", RoomKind::Direct, 0, 0),
    ]
}

// The app: the rail selection drives what the keyboard walks.

fn fake() -> FakeClient {
    rooms().into_iter().fold(
        FakeClient::new().with_account(USER, PASSWORD),
        |fake, room| fake.with_room(room, vec![]),
    )
}

fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(app.world()) {
        if Instant::now() >= deadline {
            return false;
        }
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

fn signed_in_app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ChatLogicPlugin))
        .insert_resource(ClientHandle::new(Arc::new(FakePort::new(fake()))));
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(PasswordSignIn {
            homeserver: "https://example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(PASSWORD.to_owned()),
        });
    })
    .expect("the bridge resources");
    assert!(run_until(&mut app, |w| {
        w.resource::<BevyFrontend>().shown_rooms().state().loaded
    }));
    app
}

/// The rail entry the core shows.
fn shown(app: &App) -> RailEntry {
    let client = app.world().resource::<ClientHandle>();
    client.core().navigation().snapshot().shown.clone()
}

/// The rail entry of the space `id`, as the core lists it.
fn space_entry(app: &App, id: &str) -> RailEntry {
    let client = app.world().resource::<ClientHandle>();
    let nav = client.core().navigation().snapshot();
    nav.rail
        .iter()
        .map(|item| item.entry.clone())
        .find(|entry| matches!(entry, RailEntry::Space(space) if space.as_str() == id))
        .expect("the space is on the rail")
}

fn send(app: &mut App, nav: RoomNav) -> Option<String> {
    app.world_mut().write_message(nav);
    app.update();
    app.world().resource::<RoomSelection>().room_id.clone()
}

#[test]
fn the_list_starts_on_home_and_walks_only_its_rooms() {
    let mut app = signed_in_app();
    assert_eq!(shown(&app), RailEntry::Home);
    assert_eq!(send(&mut app, RoomNav::Down).as_deref(), Some("!lone"));
    assert_eq!(send(&mut app, RoomNav::Down).as_deref(), Some("!lone"));
}

#[test]
fn switching_the_rail_walks_the_new_entry_and_drops_a_selection_outside_it() {
    let mut app = signed_in_app();
    send(&mut app, RoomNav::Down);

    // Home -> People: "!lone" is not a DM, so the selection goes.
    assert_eq!(send(&mut app, RoomNav::RailUp), None);
    assert_eq!(shown(&app), RailEntry::People);
    assert_eq!(send(&mut app, RoomNav::Last).as_deref(), Some("!bo"));

    // People -> Home -> Work.
    send(&mut app, RoomNav::RailDown);
    send(&mut app, RoomNav::RailDown);
    assert_eq!(shown(&app), space_entry(&app, "!work"));
    assert_eq!(send(&mut app, RoomNav::Down).as_deref(), Some("!team"));
    assert_eq!(send(&mut app, RoomNav::Down).as_deref(), Some("!design"));
}

#[test]
fn ctrl_arrows_move_the_rail_and_plain_arrows_move_the_list() {
    let mut app = signed_in_app();
    app.init_resource::<ButtonInput<KeyCode>>();
    let press = |app: &mut App, keys: &[KeyCode]| {
        let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        for key in keys {
            input.press(*key);
        }
        app.update();
        let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        input.release_all();
        input.clear();
    };

    press(&mut app, &[KeyCode::ControlLeft, KeyCode::ArrowUp]);
    assert_eq!(shown(&app), RailEntry::People);
    assert_eq!(app.world().resource::<RoomSelection>().room_id, None);

    press(&mut app, &[KeyCode::ArrowDown]);
    assert_eq!(shown(&app), RailEntry::People);
    assert_eq!(
        app.world().resource::<RoomSelection>().room_id.as_deref(),
        Some("!ana")
    );
}
