//! How loud each person plays is kept from one call to the next, and shown to the GUI.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::calls::CallApi as _;
use photon_api::ringing::CallKind;
use photon_api::session::{Session, SignedIn};
use photon_api::{RoomId, UserId, Volume};
use photon_core::FakeCore;
use support::{block_on, settle, signed_in_call_core};

/// A call in which each of `set` happens; the volumes shown at its start and at its end.
fn call(
    core: &FakeCore,
    session: &Session<SignedIn>,
    set: &[(&str, u8)],
) -> [Vec<(UserId, Volume)>; 2] {
    let room = RoomId::new("!room:example.org");
    let joining = core.join(session, core.idle_call(), room, CallKind::Video);
    let joined = block_on(joining).expect("the call joins");
    settle();
    let before = core.call().snapshot().volumes.to_vec();
    for (user, percent) in set {
        core.set_participant_volume(&joined, &UserId::new(*user), Volume::new(*percent));
    }
    settle();
    let after = core.call().snapshot().volumes.to_vec();
    let _idle = block_on(core.leave(joined));
    [before, after]
}

fn at(user: &str, percent: u8) -> (UserId, Volume) {
    (UserId::new(user), Volume::new(percent))
}

#[test]
fn a_volume_set_in_one_call_starts_the_next() {
    let (core, _port, session) = signed_in_call_core();
    let set = [("@bob:x", 40), ("@ana:x", 0)];
    let [before, after] = call(&core, &session, &set);
    assert!(before.is_empty());
    assert_eq!(after, [at("@ana:x", 0), at("@bob:x", 40)]);
    assert!(core.call().snapshot().volumes.is_empty(), "the call is over");

    let [before, _] = call(&core, &session, &[]);
    assert_eq!(before, [at("@ana:x", 0), at("@bob:x", 40)]);
}

#[test]
fn a_person_set_back_to_full_volume_is_forgotten() {
    let (core, _port, session) = signed_in_call_core();
    let _ = call(&core, &session, &[("@bob:x", 40), ("@bob:x", 100)]);
    let [before, _] = call(&core, &session, &[]);
    assert!(before.is_empty());
    assert!(core.calls().call_start().volumes.is_empty());
}
