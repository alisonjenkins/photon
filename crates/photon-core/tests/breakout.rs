//! Changing the breakout rooms of the running call, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::breakout::BreakoutApi;
use photon_api::calls::CallApi;
use photon_api::ringing::CallKind;
use photon_client::CallGroups;
use photon_core::Core;
use photon_core::FakePort;
use support::{SECRET, USER, block_on, fake_client, settle, signed_in, spawn_here};

#[test]
fn a_change_whose_turn_comes_after_the_call_leaves_the_rooms_as_they_were() {
    let port = FakePort::new(fake_client());
    let split = CallGroups {
        groups: vec![vec!["@bob:example.org".to_owned()], Vec::new()],
        ends_ms: None,
    };
    port.set_groups(split.clone());
    let (core, entry) = Core::new(port.clone());
    core.calls()
        .wire(Arc::new(port.call_builder()), spawn_here());
    let session = signed_in(&core, entry, USER, SECRET);
    let room = RoomId::new("!room:example.org");
    let call = block_on(core.join(&session, core.idle_call(), room, CallKind::Video))
        .unwrap_or_else(|failed| panic!("the fake call joins: {}", failed.failure));
    settle();

    let late = core.move_to_group(&call, &UserId::new("@bob:example.org"), Some(1));
    drop(core.leave(call));
    settle();
    block_on(late);
    assert_eq!(port.groups(), split);
}
