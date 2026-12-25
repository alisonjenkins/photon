//! Recording a call (spec 021 B8): who is told first, what goes in, and when it ends.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::calls::Call;
use photon_api::calls::CallApi;
use photon_api::calls::Joined;
use photon_api::recording::Recording;
use photon_api::recording::RecordingApi;
use photon_api::recording::RecordingFailure;
use photon_api::ringing::CallKind;
use photon_api::session::{Session, SignedIn};
use photon_core::{Core, FakeCore, FakePort};
use photon_platform::fake::FakeRecorder;
use support::{SECRET, USER, block_on, fake_client, settle, signed_in, spawn_here};

const ROOM: &str = "!room:example.org";

struct World {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
    recorder: Arc<FakeRecorder>,
}

impl World {
    fn in_a_call() -> (Self, Call<Joined>) {
        let port = FakePort::new(fake_client());
        let (core, entry) = Core::new(port.clone());
        core.calls()
            .wire(Arc::new(port.call_builder()), spawn_here());
        let recorder = Arc::new(FakeRecorder::default());
        core.use_recorder(Arc::<FakeRecorder>::clone(&recorder));
        let session = signed_in(&core, entry, USER, SECRET);
        let call = block_on(core.join(
            &session,
            core.idle_call(),
            RoomId::new(ROOM),
            CallKind::Voice,
        ))
        .unwrap_or_else(|failed| panic!("the fake call joins: {}", failed.failure));
        settle();
        let world = Self {
            core,
            port,
            session,
            recorder,
        };
        (world, call)
    }

    fn start(&self, call: &Call<Joined>) {
        block_on(self.core.start_recording(&self.session, call));
    }

    fn stands(&self) -> Recording {
        self.core.recording().snapshot().recording.clone()
    }
}

#[test]
fn nothing_is_recorded_until_the_room_was_told() {
    let (world, call) = World::in_a_call();
    let starting = world.core.start_recording(&world.session, &call);
    assert_eq!(world.stands(), Recording::Starting);
    assert!(!world.recorder.is_recording());
    block_on(starting);
    assert_eq!(world.stands(), Recording::On);
    assert!(world.recorder.is_recording());
    let told = world.port.told_of_calls();
    assert_eq!(told.len(), 1);
    assert!(told.iter().all(|(room, _)| room == ROOM));

    block_on(world.core.stop_recording(&world.session, &call));
    assert!(matches!(world.stands(), Recording::Saved { .. }));
    assert_eq!(world.port.told_of_calls().len(), 2, "and that it stopped");
    world.core.forget_recording();
    assert_eq!(world.stands(), Recording::Off);
}

#[test]
fn a_room_that_cannot_be_told_is_not_recorded() {
    let (world, call) = World::in_a_call();
    world.port.refuse_call_reactions(true);
    world.start(&call);
    assert_eq!(
        world.stands(),
        Recording::Failed(RecordingFailure::RoomNotTold)
    );
    assert_eq!(world.recorder.started(), 0);
}

#[test]
fn a_recording_runs_once_and_has_what_both_sides_said() {
    let (world, call) = World::in_a_call();
    world.start(&call);
    world.start(&call);
    assert_eq!(world.recorder.started(), 1);
    let tape = world.core.calls().voice().tape();
    tape.offer_heard(&vec![0.25; 9_600], 48_000, 1);
    tape.offer_said(&vec![0.5; 9_600], 48_000, 1);
    assert_eq!(world.recorder.take(1), Some(vec![0.75, 0.75]));
}

#[test]
fn a_recording_ends_with_its_call() {
    let (world, call) = World::in_a_call();
    world.start(&call);
    let _idle = block_on(world.core.leave(call));
    settle();
    assert!(!world.recorder.is_recording());
    assert!(matches!(world.stands(), Recording::Saved { .. }));
}

#[test]
fn a_call_that_ends_while_the_room_is_told_is_not_recorded() {
    let (world, call) = World::in_a_call();
    let starting = world.core.start_recording(&world.session, &call);
    let _idle = block_on(world.core.leave(call));
    settle();
    block_on(starting);
    assert_eq!(world.recorder.started(), 0);
    assert_eq!(world.stands(), Recording::Off);
}

#[test]
fn a_file_that_fails_says_why_at_any_moment() {
    let full = Recording::Failed(RecordingFailure::File {
        reason: Arc::from("the disk is full"),
    });
    let (world, call) = World::in_a_call();
    world.recorder.refuse("the disk is full");
    world.start(&call);
    assert_eq!(world.stands(), full);
    world.start(&call);
    assert_eq!(world.stands(), Recording::On, "it can be tried again");
    world.recorder.give_up("the disk is full");
    assert_eq!(world.stands(), full);
    world.start(&call);
    world.recorder.refuse("the disk is full");
    block_on(world.core.stop_recording(&world.session, &call));
    assert_eq!(world.stands(), full);
}
