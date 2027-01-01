//! Tells a phone that a call goes on, so that it lasts while the phone is locked.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use photon_platform::call_hold::HoldCall;

/// Passes each change on once, and nothing where no system was given.
#[derive(Default)]
pub struct CallHold {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    system: Option<Arc<dyn HoldCall>>,
    in_call: bool,
    told: bool,
}

impl fmt::Debug for CallHold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallHold").finish_non_exhaustive()
    }
}

impl CallHold {
    /// Ask `system` from now on.
    pub fn use_system(&self, system: Arc<dyn HoldCall>) {
        self.change(|state| {
            state.system = Some(system);
            state.told = false;
        });
    }

    /// Whether a call goes on.
    pub fn set_in_call(&self, in_call: bool) {
        self.change(|state| state.in_call = in_call);
    }

    /// The system is told under the lock, so that two changes racing cannot reach it out of
    /// order.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut state);
        let in_call = state.in_call;
        if in_call == state.told {
            return;
        }
        if let Some(system) = state.system.clone() {
            state.told = in_call;
            system.set_in_call(in_call);
        }
        drop(state);
    }
}
