//! A status that ends goes away at its time, and only if it is still the one that was written.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use photon_api::profiles::{ProfileEdit, ProfileSaveFailure, ProfilesApi};
use photon_api::session::{BoxFuture, Session, SessionApi, SignedIn};
use photon_api::settings::{Edit, SettingsApi};
use photon_api::status_end::{StatusEnd, StatusEndApi};
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use photon_core::settings::{MemoryStorage, SettingsService, SettingsStorage};
use serde_json::Value;
use support::{USER, block_on, fake_client, fake_core, fresh_signed_in};

/// Thursday 24 December 2026, 14:30 UTC.
const NOW: u64 = 1_798_122_600_000;
const HOUR: u64 = 3_600_000;

thread_local! {
    static CLOCK: Cell<u64> = const { Cell::new(NOW) };
}

fn clock() -> u64 {
    CLOCK.get()
}

struct World {
    client: FakeClient,
    core: FakeCore,
    session: Session<SignedIn>,
}

fn start(client: &FakeClient, storage: &Arc<dyn SettingsStorage>) -> World {
    let settings = SettingsService::new(Arc::clone(storage), Some(PathBuf::from("/data")), || {});
    let core = fake_core(client).with_settings(settings);
    core.set_wall_clock(clock);
    core.edit_setting("time", "zone", Edit::Choose(1))
        .expect("UTC is offered");
    let session = fresh_signed_in(&core);
    World {
        client: client.clone(),
        core,
        session,
    }
}

fn world() -> World {
    start(&fake_client(), &memory())
}

fn memory() -> Arc<dyn SettingsStorage> {
    Arc::new(MemoryStorage::default())
}

impl World {
    fn save(&self, text: &str, end: StatusEnd) -> Result<(), ProfileSaveFailure> {
        let text = Some(text.to_owned());
        block_on(self.core.save_status(&self.session, None, text, end))
    }

    /// The status text the homeserver has.
    fn status(&self) -> Option<String> {
        let profile = block_on(self.client.profile(USER)).expect("a profile");
        let status = profile.get("org.matrix.msc4426.status")?;
        status.get("text").and_then(Value::as_str).map(str::to_owned)
    }

    fn wait(&self) -> Option<BoxFuture<()>> {
        self.core.wait_status_end(&self.session)
    }

    fn end(&self) -> Option<String> {
        let end = self.core.status_end().snapshot();
        end.as_ref().as_ref().map(|end| end.when.to_string())
    }
}

/// Whether `wait` ends within a moment.
fn ends(wait: BoxFuture<()>) -> bool {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    runtime
        .block_on(async { tokio::time::timeout(Duration::from_millis(50), wait).await })
        .is_ok()
}

#[test]
fn a_status_goes_away_at_its_end_and_not_before() {
    let world = world();
    assert!(world.wait().is_none(), "there is nothing to wait for");
    world.save("Lunch", StatusEnd::Hour).expect("it is saved");
    assert_eq!(world.end().as_deref(), Some("Thursday 24 December 2026, 15:30"));

    let early = world.wait().expect("a wait");
    assert!(world.wait().is_none(), "one wait is enough");
    assert!(!ends(early));
    assert_eq!(world.status().as_deref(), Some("Lunch"));

    CLOCK.set(NOW + HOUR);
    assert!(ends(world.wait().expect("the last wait was dropped")));
    assert_eq!(world.status(), None);
    assert_eq!(world.end(), None);
    assert!(world.wait().is_none());
}

#[test]
fn an_end_that_passed_while_photon_was_closed_holds_at_the_next_start() {
    let (client, storage) = (fake_client(), memory());
    let away = StatusEnd::BackOn("2027-01-04".to_owned());
    start(&client, &storage)
        .save("On holiday", away)
        .expect("it is saved");

    CLOCK.set(NOW + 24 * HOUR * 30);
    let later = start(&client, &storage);
    assert_eq!(later.status().as_deref(), Some("On holiday"));
    assert!(ends(later.wait().expect("a wait")));
    assert_eq!(later.status(), None);
}

#[test]
fn a_status_written_since_stays() {
    let world = world();
    world.save("Lunch", StatusEnd::Hour).expect("it is saved");
    // As another client would, with no word of an end.
    let other = ProfileEdit::Status {
        emoji: None,
        text: Some("Back".to_owned()),
    };
    block_on(world.core.save_profile(&world.session, other)).expect("it is saved");

    CLOCK.set(NOW + HOUR);
    assert!(ends(world.wait().expect("a wait")));
    assert_eq!(world.status().as_deref(), Some("Back"));
}

#[test]
fn a_new_wording_keeps_the_end_and_a_new_end_stops_the_old_wait() {
    let world = world();
    world.save("Lunhc", StatusEnd::Hour).expect("it is saved");
    let first = world.wait().expect("a wait");
    world.save("Lunch", StatusEnd::Kept).expect("it is saved");
    assert_eq!(world.end().as_deref(), Some("Thursday 24 December 2026, 15:30"));
    assert!(ends(first), "the wait for the old wording goes on");

    let second = world.wait().expect("a wait for the new one");
    world.save("Lunch", StatusEnd::Never).expect("it is saved");
    assert_eq!(world.end(), None);
    assert!(ends(second));
    assert_eq!(world.status().as_deref(), Some("Lunch"));
}

#[test]
fn no_status_has_no_end_and_a_bad_day_saves_nothing() {
    let world = world();
    world.save("Lunch", StatusEnd::Hour).expect("it is saved");
    let refused = world.save("Away", StatusEnd::BackOn("Monday".to_owned()));
    assert_eq!(refused, Err(ProfileSaveFailure::NotADayAhead));
    assert_eq!(world.status().as_deref(), Some("Lunch"));

    world.save(" ", StatusEnd::Hour).expect("it is removed");
    assert_eq!(world.end(), None);
    assert!(world.wait().is_none());
}

#[test]
fn a_status_that_was_not_saved_keeps_the_end_of_the_one_there() {
    let world = world();
    world.save("Lunch", StatusEnd::Hour).expect("it is saved");
    world.client.fail_next(Operation::SaveProfile, "asked");
    world
        .save("Away", StatusEnd::Never)
        .expect_err("it is not saved");
    assert!(world.end().is_some());
}

#[test]
fn a_status_the_homeserver_keeps_is_tried_again() {
    let world = world();
    world.save("Lunch", StatusEnd::Hour).expect("it is saved");
    CLOCK.set(NOW + HOUR);
    world.client.fail_next(Operation::SaveProfile, "asked");
    assert!(!ends(world.wait().expect("a wait")), "it gave up");
    assert!(ends(world.wait().expect("a wait")));
    assert_eq!(world.status(), None);
}

#[test]
fn signing_out_stops_the_wait() {
    let world = world();
    world.save("Lunch", StatusEnd::Hour).expect("it is saved");
    let wait = world.wait().expect("a wait");
    let World { core, session, .. } = world;
    let _signed_out = block_on(core.sign_out(session));
    assert!(ends(wait));
    assert!(core.status_end().snapshot().is_none());
}
