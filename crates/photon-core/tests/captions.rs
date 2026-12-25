//! Captions of a call (spec 021 B16): when the model is fetched, when somebody listens, and
//! which words show.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::calls::{Call, CallApi, Joined};
use photon_api::captions::{Captions, CaptionsApi};
use photon_api::ringing::CallKind;
use photon_api::session::{Session, SignedIn};
use photon_core::{Core, FakeCore, FakePort};
use photon_platform::captions::CaptionNews;
use photon_platform::fake::FakeCaptioner;
use support::{SECRET, USER, block_on, fake_client, settle, signed_in, spawn_here};

const ROOM: &str = "!room:example.org";

struct World {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
    captioner: FakeCaptioner,
}

impl World {
    fn new(captioner: FakeCaptioner) -> Self {
        let port = FakePort::new(fake_client());
        let (core, entry) = Core::new(port.clone());
        core.calls()
            .wire(Arc::new(port.call_builder()), spawn_here());
        core.use_speech_model(Arc::new(captioner.clone()), None);
        let session = signed_in(&core, entry, USER, SECRET);
        Self {
            core,
            port,
            session,
            captioner,
        }
    }

    fn join(&self) -> Call<Joined> {
        let call = block_on(self.core.join(
            &self.session,
            self.core.idle_call(),
            RoomId::new(ROOM),
            CallKind::Voice,
        ))
        .unwrap_or_else(|failed| panic!("the fake call joins: {}", failed.failure));
        settle();
        call
    }

    fn show(&self, call: &Call<Joined>, on: bool) {
        self.core.show_captions(&self.session, call, on);
        settle();
    }

    fn stands(&self) -> Captions {
        self.core.captions().snapshot().captions.clone()
    }

    fn says(&self, text: &str, ended: bool) {
        self.captioner.tell(CaptionNews::Said {
            user_id: Arc::from("@bob:example.org"),
            text: text.to_owned(),
            ended,
        });
    }

    fn lines(&self) -> Vec<String> {
        let shown = self.core.captions().snapshot();
        shown.lines.iter().map(|line| line.text.clone()).collect()
    }
}

#[test]
fn nobody_listens_until_captions_are_wanted_and_after_they_are_not() {
    // Old lines are taken away by its clock.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    let _clock = runtime.enter();
    let world = World::new(FakeCaptioner::default());
    let call = world.join();
    assert!(!world.captioner.is_listening());
    world.show(&call, true);
    assert_eq!(world.stands(), Captions::Starting);
    world.captioner.tell(CaptionNews::Listening);
    assert_eq!(world.stands(), Captions::On);
    world.says("Hello", false);
    world.says("Hello there", true);
    assert_eq!(world.lines(), ["Hello there"]);

    world.show(&call, false);
    assert_eq!(world.stands(), Captions::Off);
    assert!(!world.captioner.is_listening());
    assert!(world.lines().is_empty());
}

#[test]
fn captions_end_with_the_call_and_come_back_with_the_next() {
    let world = World::new(FakeCaptioner::default());
    let call = world.join();
    world.show(&call, true);
    block_on(world.core.leave(call));
    settle();
    assert_eq!(world.stands(), Captions::Off);
    assert!(!world.captioner.is_listening());
    let _call = world.join();
    assert!(world.captioner.is_listening(), "the choice is kept");
}

#[test]
fn the_model_is_fetched_first() {
    let world = World::new(FakeCaptioner::without_model(8));
    assert_eq!(world.core.captions().snapshot().to_fetch, 8);
    let call = world.join();
    world.port.serve_file(vec![0; 8]);
    world.show(&call, true);
    assert_eq!(world.stands(), Captions::Starting);
    assert_eq!(world.core.captions().snapshot().to_fetch, 0);
    assert!(world.captioner.is_listening());
}

#[test]
fn a_model_that_does_not_come_is_said_and_can_be_tried_again() {
    let world = World::new(FakeCaptioner::without_model(8));
    let call = world.join();
    world.show(&call, true);
    assert!(matches!(world.stands(), Captions::Failed { .. }));
    // One that is too long, and one that is not whole.
    for bytes in [9, 7] {
        world.port.serve_file(vec![0; bytes]);
        world.show(&call, true);
        assert!(matches!(world.stands(), Captions::Failed { .. }));
        assert!(!world.captioner.is_listening());
    }
    world.port.serve_file(vec![0; 8]);
    world.show(&call, true);
    assert_eq!(world.stands(), Captions::Starting);
}
