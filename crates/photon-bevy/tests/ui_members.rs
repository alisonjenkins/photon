//! The open room's member list, headless, against the client fake: the header's toggle lists
//! the members by group, a press on one opens their card in front of the list, and closing the
//! card hands the keyboard back to the list until Escape closes it too.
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
use photon_client::fake::FakeClient;
use photon_client::{Membership, RoomMember, RoomSummary, UnreadCounts};
use photon_api::members::MemberGroup;
use photon_bevy::client_bridge::{
    ClientHandle, CloseProfileRequested, OpenRoomRequested, RoomOpenState, SessionControl,
};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::focus::{FocusStop, OpenPanels, UiFocus};
use photon_bevy::ui::members::ToggleMembersRequested;
use photon_bevy::ui::profile::ProfileClicked;
use serde_json::json;

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const BOB: &str = "@bob:example.org";
const ROOM: &str = "!a:example.org";

fn member(user_id: &str, name: &str, power_level: i64) -> RoomMember {
    RoomMember {
        power_level,
        user_id: user_id.to_owned(),
        display_name: Some(name.to_owned()),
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
                powers: photon_client::RoomPowers::default(),
                marks: photon_client::RoomMarks::default(),
                topic: None,
                versions: photon_client::RoomVersions::default(),
                public: false,
                call: Vec::new(),
                avatar: None,
                room_id: ROOM.to_owned(),
                display_name: "General".to_owned(),
                encrypted: false,
                call_intent: photon_client::CallIntent::Unspecified,
                unread: UnreadCounts::default(),
                membership: Membership::Joined,
                kind: photon_client::RoomKind::Room,
            },
            vec![],
        )
        .with_members(
            ROOM,
            vec![member(USER, "Tester", 100), member(BOB, "Bob", 0)],
        )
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

fn open_list(app: &mut App) {
    app.world_mut().write_message(ToggleMembersRequested);
    assert!(
        run_until(app, |w| w
            .resource::<BevyFrontend>()
            .shown_members()
            .is_some_and(|list| !list.loading)),
        "the list never finished loading"
    );
}

fn list_closed(world: &World) -> bool {
    world.resource::<BevyFrontend>().shown_members().is_none()
        && !world.resource::<OpenPanels>().members
}

fn press_escape(app: &mut App) {
    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    keys.release(KeyCode::Escape);
    keys.clear();
    keys.press(KeyCode::Escape);
}

#[test]
fn the_toggle_lists_members_by_group_and_toggles_it_away() {
    let mut app = signed_in_app(&fake());

    open_list(&mut app);

    let world = app.world();
    let list = world.resource::<BevyFrontend>().shown_members().unwrap();
    assert_eq!(list.count, 2);
    let groups: Vec<_> = list
        .groups
        .iter()
        .map(|g| {
            (
                g.group,
                g.members
                    .iter()
                    .map(|m| m.name.to_string())
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    assert_eq!(
        groups,
        [
            (MemberGroup::Admins, vec!["Tester".to_owned()]),
            (MemberGroup::Members, vec!["Bob".to_owned()]),
        ]
    );
    assert!(world.resource::<OpenPanels>().members);
    assert_eq!(world.resource::<UiFocus>().stop, FocusStop::Members);

    app.world_mut().write_message(ToggleMembersRequested);

    assert!(run_until(&mut app, list_closed), "the list stayed open");
    assert_eq!(app.world().resource::<UiFocus>().stop, FocusStop::Timeline);
}

#[test]
fn a_member_opens_their_card_in_front_and_escape_closes_card_then_list() {
    let mut app = signed_in_app(&fake());
    open_list(&mut app);
    let bob = app
        .world()
        .resource::<BevyFrontend>()
        .shown_members()
        .and_then(|list| list.groups.last())
        .and_then(|group| group.members.first())
        .map(|member| member.user.clone())
        .expect("Bob in the list");

    app.world_mut()
        .write_message(ProfileClicked { user_id: bob });

    assert!(
        run_until(&mut app, |w| w
            .resource::<BevyFrontend>()
            .shown_profile()
            .is_some_and(|card| !card.loading)),
        "Bob's card never opened"
    );
    assert_eq!(app.world().resource::<UiFocus>().stop, FocusStop::Profile);
    assert!(app.world().resource::<OpenPanels>().members);

    press_escape(&mut app);

    assert!(
        run_until(&mut app, |w| w
            .resource::<BevyFrontend>()
            .shown_profile()
            .is_none()
            && w.resource::<UiFocus>().stop == FocusStop::Members),
        "Escape did not close only the card"
    );
    assert!(app.world().resource::<OpenPanels>().members);

    press_escape(&mut app);

    assert!(
        run_until(&mut app, list_closed),
        "Escape left the list open"
    );
}

#[test]
fn closing_the_card_from_the_list_keeps_the_list() {
    let mut app = signed_in_app(&fake());
    open_list(&mut app);
    let me = app
        .world()
        .resource::<BevyFrontend>()
        .shown_members()
        .and_then(|list| list.groups.first())
        .and_then(|group| group.members.first())
        .map(|member| member.user.clone())
        .expect("me in the list");
    app.world_mut()
        .write_message(ProfileClicked { user_id: me });
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_profile()
        .is_some_and(|card| card.is_me)));

    app.world_mut().write_message(CloseProfileRequested);

    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_profile()
        .is_none()));
    assert!(
        app.world()
            .resource::<BevyFrontend>()
            .shown_members()
            .is_some()
    );
    assert_eq!(app.world().resource::<UiFocus>().stop, FocusStop::Members);
}
