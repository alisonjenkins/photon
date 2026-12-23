//! The screen stays on through a call, unless the user turned that off.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod support;

use std::sync::{Arc, Mutex};

use photon_api::settings::{Edit, SettingsApi as _};
use photon_core::FakeCore;
use photon_core::call::state::{CallError, CallState};
use photon_core::call::status::CallDetail;
use photon_platform::awake::StayAwake;
use support::{fake_client, fake_core};

/// A desktop that remembers what it was told.
#[derive(Default)]
struct Desktop(Mutex<Vec<bool>>);

impl StayAwake for Desktop {
    fn set(&self, awake: bool) {
        self.0.lock().unwrap().push(awake);
    }
}

impl Desktop {
    fn told(&self) -> Vec<bool> {
        self.0.lock().unwrap().clone()
    }
}

fn core_on(desktop: &Arc<Desktop>) -> FakeCore {
    let core = fake_core(&fake_client());
    core.use_stay_awake(Arc::<Desktop>::clone(desktop));
    core
}

fn call(core: &FakeCore, state: CallState) {
    let mut detail = CallDetail::default();
    detail.call.room_id = Some("!room:example.org".to_owned());
    detail.call.state = state;
    core.calls().publish_detail(detail);
}

fn keep_awake(core: &FakeCore, on: bool) {
    core.edit_setting("calls", "keep-awake", Edit::Toggle(on))
        .expect("the calls page takes the edit");
}

#[test]
fn the_screen_stays_on_from_joining_to_leaving_and_is_told_once() {
    let desktop = Arc::new(Desktop::default());
    let core = core_on(&desktop);
    assert_eq!(desktop.told(), Vec::<bool>::new(), "nothing is asked with no call");

    call(&core, CallState::Connected);
    call(&core, CallState::Connected);
    assert_eq!(desktop.told(), [true]);

    core.calls().publish_detail(CallDetail::default());
    assert_eq!(desktop.told(), [true, false]);
}

#[test]
fn a_call_that_failed_lets_the_screen_go_off() {
    let desktop = Arc::new(Desktop::default());
    let core = core_on(&desktop);
    call(&core, CallState::Connected);
    call(&core, CallState::Failed(CallError::ReconnectGaveUp { attempts: 5 }));
    assert_eq!(desktop.told(), [true, false]);
}

#[test]
fn the_switch_holds_in_the_call_that_runs() {
    let desktop = Arc::new(Desktop::default());
    let core = core_on(&desktop);
    keep_awake(&core, false);
    call(&core, CallState::Connected);
    assert_eq!(desktop.told(), Vec::<bool>::new());

    keep_awake(&core, true);
    assert_eq!(desktop.told(), [true]);
    keep_awake(&core, false);
    assert_eq!(desktop.told(), [true, false]);
}

#[test]
fn a_platform_that_cannot_offers_no_switch() {
    let core = fake_core(&fake_client());
    assert!(
        core.edit_setting("calls", "keep-awake", Edit::Toggle(false))
            .is_err()
    );
}
