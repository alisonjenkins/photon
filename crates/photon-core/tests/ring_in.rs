//! Ringing one more person into the running call (spec 021 B19).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::calls::Call;
use photon_api::calls::CallApi;
use photon_api::calls::Joined;
use photon_api::ring_in::RingIn;
use photon_api::ring_in::RingInApi;
use photon_api::ringing::CallKind;
use photon_api::session::{BoxFuture, Session, SignedIn};
use photon_client::CallIntent;
use photon_core::runtime::KeyClock;
use photon_core::{Core, FakeCore, FakePort};
use support::{SECRET, USER, block_on, fake_client, settle, signed_in, spawn_here};

const ROOM: &str = "!room:example.org";
const BOB: &str = "@bob:example.org";

/// Time passes only while something sleeps.
#[derive(Debug, Default)]
struct SleepClock(AtomicU64);

impl KeyClock for SleepClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn sleep(&self, ms: u64) -> BoxFuture<()> {
        self.0.fetch_add(ms, Ordering::Relaxed);
        Box::pin(async {})
    }
}

struct World {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
    clock: Arc<SleepClock>,
}

impl World {
    fn in_a_call(kind: CallKind) -> (Self, Call<Joined>) {
        let port = FakePort::new(fake_client());
        let (core, entry) = Core::new(port.clone());
        core.calls()
            .wire(Arc::new(port.call_builder()), spawn_here());
        let clock = Arc::new(SleepClock::default());
        let shared: Arc<dyn KeyClock + Send + Sync> = Arc::<SleepClock>::clone(&clock);
        let core = core.with_clock(shared);
        let session = signed_in(&core, entry, USER, SECRET);
        let call = block_on(core.join(&session, core.idle_call(), RoomId::new(ROOM), kind))
            .unwrap_or_else(|failed| panic!("the fake call joins: {}", failed.failure));
        settle();
        let world = Self {
            core,
            port,
            session,
            clock,
        };
        (world, call)
    }

    fn ring(&self, call: &Call<Joined>) -> BoxFuture<()> {
        self.core.ring_person(&self.session, call, UserId::new(BOB))
    }

    fn stands(&self) -> Option<RingIn> {
        let vm = self.core.ring_in().snapshot();
        vm.rung.first().map(|(_, ring)| *ring)
    }
}

#[test]
fn someone_rings_once_for_as_long_as_their_devices_do() {
    let (world, call) = World::in_a_call(CallKind::Voice);
    let ringing = world.ring(&call);
    assert_eq!(world.stands(), Some(RingIn::Ringing), "at once");
    block_on(world.ring(&call));
    assert_eq!(world.stands(), Some(RingIn::Ringing));
    let before = world.clock.now_ms();
    block_on(ringing);
    assert_eq!(world.stands(), None);
    assert_eq!(world.clock.now_ms().saturating_sub(before), 30_000);
    assert_eq!(
        world.port.rung_people(),
        [(ROOM.to_owned(), BOB.to_owned(), CallIntent::Audio)]
    );
}

#[test]
fn a_ring_that_did_not_go_out_says_so_and_can_be_tried_again() {
    let (world, call) = World::in_a_call(CallKind::Video);
    world.port.refuse_call_reactions(true);
    block_on(world.ring(&call));
    assert_eq!(world.stands(), Some(RingIn::Failed));
    world.port.refuse_call_reactions(false);
    block_on(world.ring(&call));
    assert_eq!(world.stands(), None);
    assert_eq!(world.port.rung_people().len(), 1);
}
