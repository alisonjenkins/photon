//! The camera is off while a phone shows something else, and comes back with Photon.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::RoomId;
use photon_api::calls::{Call, CallApi as _, Joined};
use photon_api::ringing::CallKind;
use photon_core::call::state::CallState;
use photon_core::call::status::CallDetail;
use photon_core::{FakeCallCommand, FakeCore, FakePort};
use support::{block_on, settle, signed_in_call_core};

const ROOM: &str = "!room:example.org";

struct InCall {
    core: FakeCore,
    port: FakePort,
    _joined: Call<Joined>,
}

/// In a call in [`ROOM`], with the camera on or off.
fn in_call(camera: bool) -> InCall {
    let (core, port, session) = signed_in_call_core();
    let joined = core.join(&session, core.idle_call(), RoomId::new(ROOM), CallKind::Video);
    let joined = block_on(joined).expect("the fake call joins");
    report(&core, ROOM, camera);
    InCall {
        core,
        port,
        _joined: joined,
    }
}

fn report(core: &FakeCore, room: &str, camera: bool) {
    let mut detail = CallDetail::default();
    detail.call.room_id = Some(room.to_owned());
    detail.call.state = CallState::Connected;
    detail.controls.camera_live = camera;
    core.calls().publish_detail(detail);
}

/// What the call was told about its camera, once it has heard it.
fn cameras(port: &FakePort) -> Vec<bool> {
    settle();
    let said = port.call_commands().into_iter();
    said.filter_map(|command| match command {
        FakeCallCommand::Camera { on } => Some(on),
        _ => None,
    })
    .collect()
}

#[test]
fn a_camera_goes_off_with_the_screen_and_comes_back() {
    let call = in_call(true);
    call.core.set_in_front(false);
    assert_eq!(cameras(&call.port), [false]);

    report(&call.core, ROOM, false);
    call.core.set_in_front(true);
    assert_eq!(cameras(&call.port), [false, true]);

    call.core.set_in_front(true);
    assert_eq!(cameras(&call.port), [false, true], "it comes back once");
}

#[test]
fn a_camera_that_was_off_stays_off() {
    let call = in_call(false);
    call.core.set_in_front(false);
    call.core.set_in_front(true);
    assert_eq!(cameras(&call.port), Vec::<bool>::new());
}

#[test]
fn a_camera_does_not_come_back_in_another_call() {
    let call = in_call(true);
    call.core.set_in_front(false);
    report(&call.core, "!other:example.org", false);
    call.core.set_in_front(true);
    assert_eq!(cameras(&call.port), [false]);
}
