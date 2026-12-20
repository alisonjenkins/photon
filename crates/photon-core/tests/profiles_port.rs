//! Fetching a person's profile through the port (spec 018), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::panic)]

mod support;

use elementium_client::RoomMember;
use photon_api::session::{Password, PasswordSignIn};
use photon_core::FakePort;
use photon_core::client_port::{ClientPortError, ProfilesPort, SessionPort};
use photon_core::profile::Profile;
use serde_json::{Map, Value, json};
use support::{SECRET, USER, block_on, fake_client, room_summary};

const BOB: &str = "@bob:example.org";

fn fields(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(fields) => fields,
        other => panic!("test profiles are objects, not {other}"),
    }
}

fn signed_in(port: &FakePort) {
    let request = PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: USER.to_owned(),
        password: Password::new(SECRET.to_owned()),
    };
    block_on(port.sign_in_password(request)).unwrap_or_else(|error| panic!("sign-in: {error}"));
}

#[test]
fn a_profile_comes_back_with_every_field_the_server_holds() {
    let bob = fields(json!({ "displayname": "Bob", "m.tz": "Europe/Paris", "x.custom": 1 }));
    let port = FakePort::new(fake_client().with_profile(BOB, bob.clone()));
    signed_in(&port);

    let read = block_on(port.fetch_profile(BOB.to_owned()))
        .unwrap_or_else(|error| panic!("profile: {error}"));

    assert_eq!(read, bob);
    let profile = Profile::from_fields(&read);
    assert_eq!(profile.display_name.as_deref(), Some("Bob"));
    assert_eq!(profile.time_zone.as_deref(), Some("Europe/Paris"));
}

#[test]
fn a_user_the_server_does_not_know_is_a_failure_not_an_empty_profile() {
    let port = FakePort::new(fake_client());
    signed_in(&port);

    let read = block_on(port.fetch_profile(BOB.to_owned()));

    assert!(
        matches!(
            read,
            Err(ClientPortError::Failed {
                operation: "Reading a profile",
                ..
            })
        ),
        "{read:?}"
    );
}

#[test]
fn profiles_need_a_signed_in_session() {
    let port = FakePort::new(fake_client().with_profile(BOB, Map::new()));

    let read = block_on(port.fetch_profile(BOB.to_owned()));

    assert!(
        matches!(read, Err(ClientPortError::NotSignedIn)),
        "{read:?}"
    );
}

fn member(user_id: &str) -> RoomMember {
    RoomMember {
        power_level: 0,
        user_id: user_id.to_owned(),
        display_name: None,
        avatar: None,
    }
}

#[test]
fn rooms_in_common_are_those_both_people_have_joined() {
    let client = fake_client()
        .with_room(room_summary("!games:x"), Vec::new())
        .with_room(room_summary("!work:x"), Vec::new())
        .with_room(room_summary("!dm:x"), Vec::new())
        .with_members("!games:x", vec![member(USER), member(BOB)])
        .with_members("!work:x", vec![member(USER), member("@carol:x")])
        .with_members("!dm:x", vec![member(USER), member(BOB)]);
    let port = FakePort::new(client);
    signed_in(&port);

    let shared = block_on(port.mutual_rooms(BOB.to_owned()))
        .unwrap_or_else(|error| panic!("mutual rooms: {error}"));

    assert_eq!(shared, vec!["!games:x".to_owned(), "!dm:x".to_owned()]);
}

#[test]
fn someone_in_no_room_with_us_shares_none() {
    let port = FakePort::new(fake_client().with_room(room_summary("!work:x"), Vec::new()));
    signed_in(&port);

    let shared = block_on(port.mutual_rooms(BOB.to_owned()));

    assert!(matches!(shared.as_deref(), Ok([])), "{shared:?}");
}
