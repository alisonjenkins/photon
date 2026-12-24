//! Keys pressed outside Photon act on the running call as its buttons do.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::RoomId;
use photon_api::calls::CallApi as _;
use photon_api::ringing::CallKind;
use photon_core::outside_keys::CallKey;
use support::{block_on, settle, signed_in_call_core};

#[test]
fn each_press_flips_the_call_and_does_nothing_without_one() {
    let (core, _port, session) = signed_in_call_core();
    assert!(!core.calls().press(CallKey::Mute), "no call is up");

    let room = RoomId::new("!room:example.org");
    let joined = block_on(core.join(&session, core.idle_call(), room, CallKind::Video))
        .expect("the call joins");
    let after = |key| {
        assert!(core.calls().press(key));
        settle();
        let mute = core.call().snapshot().mute;
        (mute.microphone_muted, mute.deafened)
    };
    assert_eq!(after(CallKey::Mute), (true, false));
    assert_eq!(after(CallKey::Mute), (false, false));
    assert_eq!(after(CallKey::Deafen), (true, true));
    assert_eq!(after(CallKey::Deafen), (false, false));

    let _idle = block_on(core.leave(joined));
    assert!(!core.calls().press(CallKey::Deafen), "the call is over");
}
