//! A phone is told for how long a call goes on, so that the call lasts while it is locked.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod support;

use std::sync::{Arc, Mutex};

use photon_api::settings::{Edit, SettingsApi as _};
use photon_core::FakeCore;
use photon_core::call::state::{CallError, CallState};
use photon_core::call::status::CallDetail;
use photon_platform::awake::StayAwake;
use photon_platform::call_hold::HoldCall;
use support::{fake_client, fake_core};

/// A phone that remembers what it was told.
#[derive(Default)]
struct Phone(Mutex<Vec<bool>>);

impl HoldCall for Phone {
    fn set_in_call(&self, in_call: bool) {
        self.0.lock().unwrap().push(in_call);
    }
}

/// A screen that can be kept on, so that the setting is offered.
struct Screen;

impl StayAwake for Screen {
    fn set(&self, _awake: bool) {}
}

impl Phone {
    fn told(&self) -> Vec<bool> {
        self.0.lock().unwrap().clone()
    }
}

fn core_on(phone: &Arc<Phone>) -> FakeCore {
    let core = fake_core(&fake_client());
    core.use_call_hold(Arc::<Phone>::clone(phone));
    core
}

fn call(core: &FakeCore, state: CallState) {
    let mut detail = CallDetail::default();
    detail.call.room_id = Some("!room:example.org".to_owned());
    detail.call.state = state;
    core.calls().publish_detail(detail);
}

#[test]
fn a_phone_is_told_once_that_a_call_starts_and_once_that_it_ends() {
    let phone = Arc::new(Phone::default());
    let core = core_on(&phone);
    assert_eq!(phone.told(), Vec::<bool>::new());

    call(&core, CallState::Connected);
    call(&core, CallState::Connected);
    assert_eq!(phone.told(), [true]);

    core.calls().publish_detail(CallDetail::default());
    assert_eq!(phone.told(), [true, false]);
}

#[test]
fn a_call_that_failed_is_not_held() {
    let phone = Arc::new(Phone::default());
    let core = core_on(&phone);
    call(&core, CallState::Connected);

    call(
        &core,
        CallState::Failed(CallError::ReconnectGaveUp { attempts: 5 }),
    );
    assert_eq!(phone.told(), [true, false]);
}

#[test]
fn letting_the_screen_go_off_does_not_end_the_hold() {
    let phone = Arc::new(Phone::default());
    let core = core_on(&phone);
    core.use_stay_awake(Arc::new(Screen));
    call(&core, CallState::Connected);

    core.edit_setting("calls", "keep-awake", Edit::Toggle(false))
        .expect("the setting changes");
    assert_eq!(phone.told(), [true]);
}
