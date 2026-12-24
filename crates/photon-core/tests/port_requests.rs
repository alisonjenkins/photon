//! `FakePort` keeps a log of the requests the core made of it, so a GUI's action-coverage
//! test can check that the action it drove reached the port (spec 017 FR-005).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_client::fake::FakeClient;
use photon_core::FakePort;
use photon_core::client_port::{Password, PasswordSignIn, RoomsPort, SessionPort, SsoSignIn};
use support::{block_on, room_summary};

const ROOM: &str = "!room:example.org";

fn port() -> FakePort {
    let client = FakeClient::new()
        .with_account("@alice:example.org", "pw")
        .with_room(room_summary(ROOM), Vec::new());
    FakePort::new(client)
}

#[test]
fn a_new_port_has_logged_nothing() {
    assert!(port().requests().is_empty());
}

#[test]
fn each_request_is_logged_by_name_in_order_when_it_is_made() {
    let port = port();
    // Not awaited: the request is logged when it is made, not when its future runs.
    drop(port.sign_in_sso(SsoSignIn {
        homeserver: "https://example.org".to_owned(),
        create_account: false,
    }));
    block_on(port.sign_in_password(PasswordSignIn {
        homeserver: "https://example.org".to_owned(),
        username: "@alice:example.org".to_owned(),
        password: Password::new("pw".to_owned()),
    }))
    .expect("signs in");
    block_on(port.open_room(ROOM.to_owned())).expect("opens");
    block_on(port.sign_out()).expect("signs out");
    assert_eq!(
        port.requests(),
        ["sign_in_sso", "sign_in_password", "open_room", "sign_out"]
    );
}

#[test]
fn taking_the_log_empties_it_for_every_clone() {
    let port = port();
    let clone = port.clone();
    drop(clone.sign_out());
    assert_eq!(port.take_requests(), ["sign_out"]);
    assert!(clone.requests().is_empty());
}
