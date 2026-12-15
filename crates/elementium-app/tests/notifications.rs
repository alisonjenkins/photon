//! Notifications for new messages, headless, against the client fake: the core pushes a notice
//! when sync reports a rising count, and the app shows it unless settings turned them off. Which
//! changes notify is the core's, tested in `photon-core`'s `notify_events`.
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
use elementium_app::client_bridge::{ClientHandle, RoomsState, SignInRequested};
use elementium_app::client_port::{FakePort, Password, PasswordSignIn};
use elementium_app::notifications::{
    MENTIONED, Mentioned, NotificationPlugin, ShowNotification, unread_line,
};
use elementium_app::runtime::RuntimePlugin;
use elementium_app::settings::sections::notifications::NotificationPrefs;
use elementium_app::ui::ChatLogicPlugin;
use elementium_client::fake::FakeClient;
use elementium_client::{Membership, RoomKind, RoomSummary, UnreadCounts};

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const GENERAL: &str = "!a:example.org";
const RELEASES: &str = "!b:example.org";

fn room(id: &str, name: &str, unread: u64) -> RoomSummary {
    mentioned(id, name, unread, 0)
}

fn mentioned(id: &str, name: &str, unread: u64, highlights: u64) -> RoomSummary {
    RoomSummary {
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: name.to_owned(),
        encrypted: true,
        unread: UnreadCounts {
            messages: 0,
            notifications: unread,
            highlights,
        },
        membership: Membership::Joined,
        kind: RoomKind::Room,
    }
}

/// Every notification written, in order.
#[derive(Resource, Default)]
struct Shown(Vec<ShowNotification>);

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn collect(mut reader: MessageReader<ShowNotification>, mut shown: ResMut<Shown>) {
    shown.0.extend(reader.read().cloned());
}

/// Every mention written, in order.
#[derive(Resource, Default)]
struct Mentions(Vec<Mentioned>);

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn collect_mentions(mut reader: MessageReader<Mentioned>, mut seen: ResMut<Mentions>) {
    seen.0.extend(reader.read().cloned());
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

/// The app signed in over the fake, and the port to report room list changes through.
fn signed_in_app() -> (App, FakePort) {
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(room(GENERAL, "General", 0), vec![])
        .with_room(room(RELEASES, "Releases", 3), vec![]);
    let port = FakePort::new(client);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        RuntimePlugin,
        ChatLogicPlugin,
        NotificationPlugin,
    ))
    .insert_resource(ClientHandle::new(Arc::new(port.clone())))
    .init_resource::<Shown>()
    .init_resource::<Mentions>()
    .add_systems(PostUpdate, (collect, collect_mentions));
    app.world_mut()
        .write_message(SignInRequested(PasswordSignIn {
            homeserver: "https://example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(PASSWORD.to_owned()),
        }));
    assert!(run_until(&mut app, |w| w.resource::<RoomsState>().loaded));
    app.update();
    (app, port)
}

/// Sync reports the list with `general` and `releases` as given, and the app takes it in.
fn report(app: &mut App, port: &FakePort, general: RoomSummary, releases: RoomSummary) {
    port.report_rooms(vec![general, releases]);
    for _ in 0..3 {
        app.update();
    }
}

fn shown(app: &App) -> &[ShowNotification] {
    &app.world().resource::<Shown>().0
}

#[test]
fn rooms_already_unread_at_sign_in_do_not_notify() {
    let (mut app, _port) = signed_in_app();
    app.update();
    assert!(shown(&app).is_empty(), "{:?}", shown(&app));
}

#[test]
fn a_new_message_notifies_with_the_room_name_and_count() {
    let (mut app, port) = signed_in_app();
    report(
        &mut app,
        &port,
        room(GENERAL, "General", 0),
        room(RELEASES, "Releases", 4),
    );
    assert_eq!(
        shown(&app),
        [ShowNotification {
            room_id: RELEASES.to_owned(),
            title: "Releases".to_owned(),
            body: unread_line(4),
        }]
    );
}

#[test]
fn a_mention_says_so() {
    let (mut app, port) = signed_in_app();
    report(
        &mut app,
        &port,
        mentioned(GENERAL, "General", 1, 1),
        room(RELEASES, "Releases", 3),
    );
    assert_eq!(shown(&app).len(), 1, "{:?}", shown(&app));
    assert_eq!(shown(&app)[0].body, MENTIONED);
}

#[test]
fn a_mention_is_announced_for_the_mention_sound_even_with_notifications_off() {
    let (mut app, port) = signed_in_app();
    app.world_mut().resource_mut::<NotificationPrefs>().desktop = false;
    report(
        &mut app,
        &port,
        mentioned(GENERAL, "General", 1, 1),
        room(RELEASES, "Releases", 3),
    );
    assert!(shown(&app).is_empty(), "{:?}", shown(&app));
    assert_eq!(
        app.world().resource::<Mentions>().0,
        [Mentioned {
            room_id: GENERAL.to_owned()
        }]
    );

    report(
        &mut app,
        &port,
        mentioned(GENERAL, "General", 1, 1),
        room(RELEASES, "Releases", 5),
    );
    assert_eq!(
        app.world().resource::<Mentions>().0.len(),
        1,
        "a plain message is not a mention"
    );
}

#[test]
fn turning_notifications_back_on_does_not_replay_what_came_in_meanwhile() {
    let (mut app, port) = signed_in_app();
    app.world_mut().resource_mut::<NotificationPrefs>().desktop = false;
    report(
        &mut app,
        &port,
        room(GENERAL, "General", 2),
        room(RELEASES, "Releases", 3),
    );
    app.world_mut().resource_mut::<NotificationPrefs>().desktop = true;
    report(
        &mut app,
        &port,
        room(GENERAL, "General", 2),
        room(RELEASES, "Releases", 3),
    );
    assert!(shown(&app).is_empty(), "{:?}", shown(&app));
}
