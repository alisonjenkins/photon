//! Who in the running call is verified (spec 021 B18): when people are looked up, and what
//! speaks for a person with several devices.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::call_trust::CallTrust;
use photon_api::call_trust::CallTrustApi;
use photon_api::calls::Call;
use photon_api::calls::CallApi;
use photon_api::calls::Joined;
use photon_api::ringing::CallKind;
use photon_api::session::{Session, SignedIn};
use photon_core::{Core, FakeCore, FakePort};
use support::{SECRET, USER, block_on, fake_client, settle, signed_in, spawn_here};

const BOB: &str = "@bob:example.org";
const ANA: &str = "@ana:example.org";

struct World {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
}

impl World {
    fn new() -> Self {
        let port = FakePort::new(fake_client());
        let (core, entry) = Core::new(port.clone());
        core.calls()
            .wire(Arc::new(port.call_builder()), spawn_here());
        let session = signed_in(&core, entry, USER, SECRET);
        Self {
            core,
            port,
            session,
        }
    }

    fn join(&self) -> Call<Joined> {
        let joined = block_on(self.core.join(
            &self.session,
            self.core.idle_call(),
            RoomId::new("!room:example.org"),
            CallKind::Video,
        ))
        .unwrap_or_else(|failed| panic!("the fake call joins: {}", failed.failure));
        settle();
        joined
    }

    /// These devices of others are in the call, and everything that follows from it is done.
    fn others(&self, devices: &[(&str, &str)]) {
        self.port.set_call_devices(devices);
        settle();
        self.poll();
    }

    fn poll(&self) {
        while let Some(look) = self.core.poll_call_trust(&self.session) {
            block_on(look);
        }
    }

    fn of(&self, user: &str) -> Option<CallTrust> {
        self.core.call_trust().snapshot().of(&UserId::new(user))
    }
}

#[test]
fn everyone_in_the_call_is_looked_up_and_whoever_leaves_goes() {
    let world = World::new();
    world.port.set_call_trust(BOB, "B1", CallTrust::Verified);
    world.port.set_call_trust(ANA, "A1", CallTrust::Unverified);
    let _call = world.join();
    world.others(&[(BOB, "B1"), (ANA, "A1")]);
    assert_eq!(world.of(BOB), Some(CallTrust::Verified));
    assert_eq!(world.of(ANA), Some(CallTrust::Unverified));
    world.others(&[(ANA, "A1")]);
    assert_eq!(world.of(BOB), None);
    assert_eq!(world.of(ANA), Some(CallTrust::Unverified));
}

#[test]
fn a_persons_worst_device_speaks_for_them() {
    let world = World::new();
    world.port.set_call_trust(BOB, "B1", CallTrust::UnsignedDevice);
    world.port.set_call_trust(BOB, "B2", CallTrust::Verified);
    let _call = world.join();
    world.others(&[(BOB, "B1"), (BOB, "B2")]);
    assert_eq!(world.of(BOB), Some(CallTrust::UnsignedDevice));
    world.others(&[(BOB, "B2")]);
    assert_eq!(world.of(BOB), Some(CallTrust::Verified));
}

#[test]
fn a_change_of_keys_is_a_new_look_and_nothing_else_is() {
    let world = World::new();
    world.port.set_call_trust(BOB, "B1", CallTrust::Verified);
    let _call = world.join();
    world.others(&[(BOB, "B1")]);
    let looks = world.port.call_trust_looks();
    world.poll();
    world.others(&[(BOB, "B1")]);
    assert_eq!(world.port.call_trust_looks(), looks);
    world.port.set_call_trust(BOB, "B1", CallTrust::IdentityChanged);
    world.poll();
    assert_eq!(world.of(BOB), Some(CallTrust::IdentityChanged));
}

#[test]
fn a_change_during_a_look_is_looked_up_after_it() {
    let world = World::new();
    world.port.set_call_trust(BOB, "B1", CallTrust::Verified);
    let _call = world.join();
    world.port.set_call_devices(&[(BOB, "B1")]);
    settle();
    let look = world.core.poll_call_trust(&world.session).expect("a look");
    world.port.set_call_trust(BOB, "B1", CallTrust::IdentityChanged);
    assert!(world.core.poll_call_trust(&world.session).is_none());
    block_on(look);
    assert_eq!(world.of(BOB), Some(CallTrust::Verified));
    world.poll();
    assert_eq!(world.of(BOB), Some(CallTrust::IdentityChanged));
}

#[test]
fn a_look_for_people_who_left_meanwhile_shows_nobody() {
    let world = World::new();
    world.port.set_call_trust(BOB, "B1", CallTrust::Verified);
    let _call = world.join();
    world.port.set_call_devices(&[(BOB, "B1")]);
    settle();
    let look = world.core.poll_call_trust(&world.session).expect("a look");
    world.port.set_call_devices(&[]);
    settle();
    assert!(world.core.poll_call_trust(&world.session).is_none());
    block_on(look);
    assert_eq!(world.of(BOB), None);
}

#[test]
fn nobody_is_looked_up_outside_a_call_or_for_this_account() {
    let world = World::new();
    world.port.set_call_trust(BOB, "B1", CallTrust::Verified);
    world.poll();
    let _call = world.join();
    world.others(&[(USER, "OTHER")]);
    assert_eq!(world.port.call_trust_looks(), 0);
    assert_eq!(world.of(USER), None);
}
