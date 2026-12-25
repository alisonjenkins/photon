//! Changing the stage of the running call, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::calls::CallApi;
use photon_api::ringing::CallKind;
use photon_api::stage::StageApi;
use photon_client::CallStage;
use photon_core::Core;
use photon_core::FakePort;
use support::{SECRET, USER, block_on, fake_client, settle, signed_in, spawn_here};

#[test]
fn a_change_whose_turn_comes_after_the_call_leaves_the_stage_as_it_was() {
    let port = FakePort::new(fake_client());
    let people = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    port.set_stage(CallStage {
        on: true,
        invited: people(&["@bob:example.org"]),
        hosts: people(&[USER]),
    });
    let (core, entry) = Core::new(port.clone());
    core.calls()
        .wire(Arc::new(port.call_builder()), spawn_here());
    let session = signed_in(&core, entry, USER, SECRET);
    let room = RoomId::new("!room:example.org");
    let call = block_on(core.join(&session, core.idle_call(), room, CallKind::Video))
        .unwrap_or_else(|failed| panic!("the fake call joins: {}", failed.failure));
    settle();
    let cat = UserId::new("@cat:example.org");

    block_on(core.let_speak(&call, &cat, true));
    assert_eq!(port.stage().invited.len(), 2);

    let late = core.let_speak(&call, &cat, false);
    drop(core.leave(call));
    settle();
    block_on(late);
    assert!(port.stage().on, "everybody is heard");
    assert_eq!(port.stage().invited.len(), 2);
}
