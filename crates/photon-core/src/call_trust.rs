//! Who in the running call is verified, served through `CallTrustApi` (spec 021 B18).
//!
//! The devices in the call are looked up when they change and when any key this account knows
//! does. One look runs at a time; what changes during it asks for another.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::call_trust::{CallTrust, CallTrustVm};
use photon_api::{Observable, UserId};

use crate::request_ui_wake;

/// The other people's devices in the call: (user id, device id).
pub type Devices = Vec<(String, String)>;

#[derive(Debug, Default)]
struct State {
    /// The revision of the call's detail `devices` was read from.
    revision: Option<u64>,
    devices: Devices,
    /// The devices are to be looked up, or looked up again.
    stale: bool,
    /// A look is on its way.
    reading: bool,
}

/// What is known about the people in the running call.
#[derive(Debug)]
pub struct CallTrustShared {
    vm: Observable<CallTrustVm>,
    state: Mutex<State>,
}

impl Default for CallTrustShared {
    fn default() -> Self {
        Self {
            vm: Observable::new(CallTrustVm::default(), request_ui_wake),
            state: Mutex::default(),
        }
    }
}

impl CallTrustShared {
    pub const fn vm(&self) -> &Observable<CallTrustVm> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, vm: CallTrustVm) {
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
    }

    /// The revision of the call's detail last followed.
    pub fn revision(&self) -> Option<u64> {
        self.state().revision
    }

    /// `devices` of others are in the call now, as of the detail's `revision`.
    pub fn follow(&self, revision: u64, devices: Devices) {
        let mut state = self.state();
        state.revision = Some(revision);
        if state.devices == devices {
            return;
        }
        state.stale = !devices.is_empty();
        state.devices = devices;
        // Whoever left goes now; whoever came waits for the look.
        let known = self.vm.snapshot();
        let people = known
            .people
            .iter()
            .filter(|(user, _)| state.devices.iter().any(|(here, _)| here == user.as_str()))
            .cloned()
            .collect();
        drop(state);
        self.publish(CallTrustVm { people });
    }

    /// Some device or identity changed, maybe of someone in the call.
    pub fn changed(&self) {
        let mut state = self.state();
        state.stale = !state.devices.is_empty();
    }

    /// The devices to look up now, if any. [`Self::found`] must follow.
    pub fn to_look_up(&self) -> Option<Devices> {
        let mut state = self.state();
        if !state.stale || state.reading {
            return None;
        }
        state.stale = false;
        state.reading = true;
        Some(state.devices.clone())
    }

    /// The look for `asked` ended with `found`, or could not be done.
    pub fn found(&self, asked: &Devices, found: Option<Vec<(String, CallTrust)>>) {
        let mut state = self.state();
        state.reading = false;
        if let Some(found) = found.filter(|_| state.devices == *asked) {
            self.publish(vm_of(found));
        }
        if state.stale {
            request_ui_wake();
        }
    }
}

/// One entry for each person, as their worst device is.
fn vm_of(found: Vec<(String, CallTrust)>) -> CallTrustVm {
    let mut people: BTreeMap<String, CallTrust> = BTreeMap::new();
    for (user, trust) in found {
        let worst = people.entry(user).or_insert(trust);
        *worst = trust.max(*worst);
    }
    CallTrustVm {
        people: people
            .into_iter()
            .map(|(user, trust)| (UserId::new(user), trust))
            .collect::<Arc<[_]>>(),
    }
}
