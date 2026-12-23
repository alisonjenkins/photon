//! Keeps the screen on through a call, unless the user turned that off.

use std::sync::{Arc, Mutex, PoisonError};

use photon_platform::awake::StayAwake;

/// Whether the screen is kept on, and through what.
#[derive(Default)]
pub struct KeepAwake {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Set once by the frontend; until then there is nothing to keep on or to switch.
    desktop: Option<Arc<dyn StayAwake>>,
    in_call: bool,
    wanted: bool,
    /// What the desktop was last told.
    told: bool,
}

impl std::fmt::Debug for KeepAwake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeepAwake")
            .field("offered", &self.is_offered())
            .finish_non_exhaustive()
    }
}

impl KeepAwake {
    pub fn use_desktop(&self, desktop: Arc<dyn StayAwake>) {
        self.change(|state| state.desktop = Some(desktop));
    }

    /// Whether this platform can keep the screen on.
    pub fn is_offered(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.desktop.is_some()
    }

    pub fn set_in_call(&self, in_call: bool) {
        self.change(|state| state.in_call = in_call);
    }

    pub fn set_wanted(&self, wanted: bool) {
        self.change(|state| state.wanted = wanted);
    }

    /// Makes `change`, and tells the desktop when what it was told no longer holds.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut state);
        let awake = state.in_call && state.wanted;
        if awake != state.told
            && let Some(desktop) = state.desktop.clone()
        {
            state.told = awake;
            // Told under the lock, so that two changes racing cannot reach it out of order.
            desktop.set(awake);
        }
        drop(state);
    }
}
