//! A person's profile card, headless, against the client fake: a click on a sender's name fills
//! the card from the homeserver, and Close or Escape puts it away and hands focus back.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use elementium_client::fake::FakeClient;
use elementium_client::{Membership, RoomMember, RoomSummary, UnreadCounts};
use photon_api::timeline::TimelineApi;
use photon_bevy::client_bridge::{
    ClientHandle, CloseProfileRequested, OpenRoomRequested, RoomOpenState, SessionControl,
};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::focus::{FocusStop, OpenPanels, UiFocus};
use photon_bevy::ui::profile::ProfileClicked;
use serde_json::json;

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const BOB: &str = "@bob:example.org";
const ROOM: &str = "!a:example.org";

fn member(user_id: &str) -> RoomMember {
    RoomMember {
        power_level: 0,
        user_id: user_id.to_owned(),
        display_name: None,
        avatar: None,
    }
}

fn fake() -> FakeClient {
    let serde_json::Value::Object(bob) = json!({
        "displayname": "Bob",
        "com.alisonjenkins.photon.about": "hi",
    }) else {
        panic!("an object");
    };
    FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(
            RoomSummary {
                powers: elementium_client::RoomPowers::default(),
                call: Vec::new(),
                avatar: None,
                room_id: ROOM.to_owned(),
                display_name: "General".to_owned(),
                encrypted: false,
                unread: UnreadCounts::default(),
                membership: Membership::Joined,
                kind: elementium_client::RoomKind::Room,
            },
            vec![],
        )
        .with_members(ROOM, vec![member(USER), member(BOB)])
        .with_profile(BOB, bob)
}

/// Update until `done` holds, at most five seconds, so a broken test fails instead of hanging.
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

fn signed_in_app(client: &FakeClient) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ChatLogicPlugin))
        .insert_resource(ClientHandle::new(Arc::new(FakePort::new(client.clone()))))
        .init_resource::<ButtonInput<KeyCode>>();
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(PasswordSignIn {
            homeserver: "https://example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(PASSWORD.to_owned()),
        });
    })
    .expect("the bridge resources");
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    app.world_mut().write_message(OpenRoomRequested {
        room_id: ROOM.to_owned(),
    });
    assert!(run_until(&mut app, |w| matches!(
        w.resource::<RoomOpenState>(),
        RoomOpenState::Open(_)
    )));
    app
}

fn click_bob(app: &mut App) {
    let bob = app
        .world()
        .resource::<ClientHandle>()
        .core()
        .parse_user_id(BOB)
        .expect("a user id");
    app.world_mut()
        .write_message(ProfileClicked { user_id: bob });
    assert!(
        run_until(app, |w| w
            .resource::<BevyFrontend>()
            .shown_profile()
            .is_some_and(|card| !card.loading)),
        "the card never finished loading"
    );
}

fn card_closed(world: &World) -> bool {
    world.resource::<BevyFrontend>().shown_profile().is_none()
        && !world.resource::<OpenPanels>().profile
}

#[test]
fn clicking_a_name_fills_the_card_and_close_puts_it_away() {
    let mut app = signed_in_app(&fake());

    click_bob(&mut app);

    let world = app.world();
    let card = world.resource::<BevyFrontend>().shown_profile().unwrap();
    assert_eq!(&*card.title, "Bob");
    assert_eq!(card.about.as_deref(), Some("hi"));
    assert!(!card.is_me);
    assert!(world.resource::<OpenPanels>().profile);
    assert_eq!(world.resource::<UiFocus>().stop, FocusStop::Profile);

    app.world_mut().write_message(CloseProfileRequested);

    assert!(run_until(&mut app, card_closed), "the card stayed open");
    assert_eq!(app.world().resource::<UiFocus>().stop, FocusStop::Timeline);
}

#[test]
fn escape_closes_the_card() {
    let mut app = signed_in_app(&fake());
    click_bob(&mut app);

    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);

    assert!(
        run_until(&mut app, card_closed),
        "Escape left the card open"
    );
}
