//! Streamer mode at work: follows the settings and this device's part in a call, and says
//! whether personal details are hidden and calls for attention held back.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::Observable;

use crate::request_ui_wake;
use crate::settings::SettingsService;
use crate::settings::sections::notifications::OwnCall;
use crate::settings::sections::streamer::StreamerPrefs;

/// Told whether personal details are hidden, each time that changes.
type Hide = Box<dyn Fn(bool) + Send + Sync>;

struct State {
    settings: Arc<SettingsService>,
    call: OwnCall,
}

/// What streamer mode does now.
pub struct Streamer {
    state: Mutex<State>,
    hidden: Observable<bool>,
    /// The parts of the core that show personal details.
    hide: Mutex<Vec<Hide>>,
}

impl fmt::Debug for Streamer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Streamer").finish_non_exhaustive()
    }
}

impl Streamer {
    pub(crate) fn new(settings: Arc<SettingsService>) -> Self {
        Self {
            state: Mutex::new(State {
                settings,
                call: OwnCall::None,
            }),
            hidden: Observable::new(false, request_ui_wake),
            hide: Mutex::default(),
        }
    }

    pub(crate) const fn hidden(&self) -> &Observable<bool> {
        &self.hidden
    }

    /// Tell `hide` whether personal details are hidden, from now on.
    pub(crate) fn tell(&self, hide: Hide) {
        self.hide
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(hide);
    }

    pub(crate) fn use_settings(&self, settings: Arc<SettingsService>) {
        self.state().settings = settings;
        self.refresh();
    }

    pub(crate) fn set_call(&self, call: OwnCall) {
        let mut state = self.state();
        if state.call != call {
            state.call = call;
            drop(state);
            self.refresh();
        }
    }

    /// Whether pop-ups and the sounds that call for attention are held back.
    pub(crate) fn silences(&self) -> bool {
        let state = self.state();
        prefs(&state).silences(state.call)
    }

    /// The settings may have changed: do as they say.
    pub(crate) fn refresh(&self) {
        // Held to the end, so of two changes that race the last one stands.
        let hide = self.hide.lock().unwrap_or_else(PoisonError::into_inner);
        let hidden = {
            let state = self.state();
            prefs(&state).hides(state.call)
        };
        if *self.hidden.snapshot() == hidden {
            return;
        }
        tracing::info!(hidden, "streamer mode: personal details");
        self.hidden.publish(hidden);
        for hide in &*hide {
            hide(hidden);
        }
        drop(hide);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn prefs(state: &State) -> StreamerPrefs {
    state.settings.value::<StreamerPrefs>().unwrap_or_default()
}
