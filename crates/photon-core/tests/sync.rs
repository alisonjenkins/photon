//! `SyncApi` over the fake client: the core reports sync, restarts a failed one after a wait
//! that grows, hands out one restart at a time, and forgets it all on sign-out.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::{Arc, Mutex, PoisonError};

use photon_client::SyncStatus;
use photon_client::fake::{FakeClient, Operation};
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_api::sync::{SyncApi, SyncConnection, SyncVm};
use photon_core::FakeCore;
use photon_core::runtime::KeyClock;
use photon_core::sync::{FIRST_RETRY_DELAY, retry_delay};
use support::{block_on, fake_client, signed_in_core};

/// A clock whose waits end at once and are written down, so a test sees each delay asked for.
#[derive(Debug, Default)]
struct RecordingClock {
    waits: Mutex<Vec<u64>>,
}

impl RecordingClock {
    fn waits(&self) -> Vec<u64> {
        self.waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl KeyClock for RecordingClock {
    fn now_ms(&self) -> u64 {
        0
    }

    fn sleep(&self, ms: u64) -> photon_platform::BoxFuture<'static, ()> {
        self.waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ms);
        Box::pin(async {})
    }
}

fn ms(delay: std::time::Duration) -> u64 {
    u64::try_from(delay.as_millis()).expect("a short delay")
}

struct World {
    client: FakeClient,
    core: FakeCore,
    session: Session<SignedIn>,
    clock: Arc<RecordingClock>,
}

impl World {
    fn new() -> Self {
        let client = fake_client();
        let (core, session) = signed_in_core(&client);
        let clock = Arc::new(RecordingClock::default());
        let shared: Arc<dyn KeyClock + Send + Sync> = Arc::<RecordingClock>::clone(&clock);
        let core = core.with_clock(shared);
        Self {
            client,
            core,
            session,
            clock,
        }
    }

    fn vm(&self) -> SyncVm {
        (*self.core.sync().snapshot()).clone()
    }

    fn fail(&self, message: &str) {
        self.client.set_sync_status(SyncStatus::Error {
            message: message.to_owned(),
        });
    }
}

#[test]
fn nothing_reported_means_no_banner_and_no_restart() {
    let world = World::new();
    assert!(world.core.poll_sync(&world.session).is_none());
    assert_eq!(world.vm(), SyncVm::default());
    assert_eq!(world.vm().banner(), None);
}

#[test]
fn offline_is_shown_and_left_to_the_sdk() {
    let world = World::new();
    world.client.set_sync_status(SyncStatus::Offline);
    assert!(world.core.poll_sync(&world.session).is_none());
    assert_eq!(world.vm().connection, SyncConnection::Offline);
    assert!(world.vm().banner().is_some());
    assert_eq!(world.client.sync_restarts(), 0);
}

#[test]
fn a_failed_sync_is_restarted_after_the_first_delay_and_the_banner_goes() {
    let world = World::new();
    world.fail("the server said no");
    let restart = world.core.poll_sync(&world.session).expect("a restart");
    assert_eq!(
        world.vm().connection,
        SyncConnection::Failed {
            message: "the server said no".to_owned()
        }
    );
    assert!(
        world.core.poll_sync(&world.session).is_none(),
        "one restart at a time"
    );
    assert_eq!(world.client.sync_restarts(), 0, "nothing before it runs");

    block_on(restart);
    assert_eq!(world.clock.waits(), [ms(FIRST_RETRY_DELAY)]);
    assert_eq!(world.client.sync_restarts(), 1);
    assert_eq!(world.vm().attempt, 1);

    // The fake reports sync running again once restarted.
    assert!(world.core.poll_sync(&world.session).is_none());
    assert_eq!(
        world.vm(),
        SyncVm {
            returns: 1,
            ..SyncVm::default()
        }
    );
}

#[test]
fn only_sync_that_was_away_counts_as_a_return() {
    let world = World::new();
    let returns_after = |status| {
        world.client.set_sync_status(status);
        assert!(world.core.poll_sync(&world.session).is_none());
        world.vm().returns
    };
    assert_eq!(returns_after(SyncStatus::Running), 0, "the first start");
    assert_eq!(returns_after(SyncStatus::Offline), 0, "still away");
    assert_eq!(returns_after(SyncStatus::Running), 1);
    assert_eq!(
        returns_after(SyncStatus::Running),
        2,
        "a break too short to be seen"
    );
    assert!(world.core.poll_sync(&world.session).is_none());
    assert_eq!(world.vm().returns, 2, "nothing new was reported");
}

#[test]
fn a_sync_that_keeps_failing_waits_longer_before_each_restart() {
    let world = World::new();
    world
        .client
        .fail_always(Operation::RestartSync, "still broken");
    world.fail("the server said no");
    for _ in 0..3 {
        let restart = world.core.poll_sync(&world.session).expect("a restart");
        block_on(restart);
    }
    assert_eq!(
        world.clock.waits(),
        [ms(retry_delay(0)), ms(retry_delay(1)), ms(retry_delay(2))]
    );
    assert_eq!(world.vm().attempt, 3);
    assert!(matches!(
        world.vm().connection,
        SyncConnection::Failed { .. }
    ));
}

#[test]
fn going_offline_during_the_wait_skips_the_restart() {
    let world = World::new();
    world.fail("the server said no");
    let restart = world.core.poll_sync(&world.session).expect("a restart");
    world.client.set_sync_status(SyncStatus::Offline);
    assert!(world.core.poll_sync(&world.session).is_none());
    block_on(restart);
    assert_eq!(world.client.sync_restarts(), 0);
    assert_eq!(world.vm().attempt, 0);
}

#[test]
fn signing_out_forgets_the_lost_connection_and_the_planned_restart() {
    let World {
        client,
        core,
        session,
        ..
    } = World::new();
    client.set_sync_status(SyncStatus::Error {
        message: "the server said no".to_owned(),
    });
    let restart = core.poll_sync(&session).expect("a restart");
    let _signed_out = block_on(core.sign_out(session));
    assert_eq!(*core.sync().snapshot(), SyncVm::default());
    block_on(restart);
    assert_eq!(client.sync_restarts(), 0);
}

#[test]
fn restart_sync_restarts_it_now() {
    let world = World::new();
    block_on(world.core.restart_sync(&world.session));
    assert_eq!(world.client.sync_restarts(), 1);
    assert!(world.clock.waits().is_empty(), "no wait when asked");
}

#[test]
fn the_restart_is_made_off_the_runtime_and_waits_on_it() {
    // A GUI thread has no async runtime: making the restart must not start the timer.
    let client = fake_client();
    let (core, session) = signed_in_core(&client);
    client.set_sync_status(SyncStatus::Error {
        message: "the server said no".to_owned(),
    });
    let restart = core.poll_sync(&session).expect("a restart");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("a runtime");
    runtime.block_on(restart);
    assert_eq!(client.sync_restarts(), 1);
}
