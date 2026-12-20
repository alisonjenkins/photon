//! When a watch party's controls step aside.
//!
//! While a screen is watched, the call bar and the pointer hide once the mouse has rested for
//! [`CALM_AFTER`]. Any input brings them back. The rule itself lives in
//! `photon_api::watch_calm`, so a GUI's own windows use the same rest time.
//!
//! [`WatchShared`] keeps the last input and publishes `WatchVm` (spec 017, T025): a GUI
//! reports what it sees through `CallApi::watch_activity` and is told when to report again.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use photon_api::calls::WatchVm;
use photon_api::{Millis, Observable};

use crate::request_ui_wake;

pub use photon_api::watch_calm::{CALM_AFTER, calm};

/// When the last input came, and whether a watch party was on then.
#[derive(Debug, Clone, Copy)]
struct LastInput {
    at: Millis,
    watching: bool,
}

/// The watch party's calm, as the GUI's reports settle it.
#[derive(Debug)]
pub struct WatchShared {
    vm: Observable<WatchVm>,
    last: Mutex<Option<LastInput>>,
}

impl Default for WatchShared {
    fn default() -> Self {
        Self {
            vm: Observable::new(WatchVm::default(), request_ui_wake),
            last: Mutex::new(None),
        }
    }
}

impl WatchShared {
    #[must_use]
    pub const fn vm(&self) -> &Observable<WatchVm> {
        &self.vm
    }

    /// Settle the calm at `now`, given whether a screen is watched and whether input came;
    /// returns how long until it is due to change with no input. Starting or ending a watch
    /// party counts as input.
    pub fn activity(&self, watching: bool, input: bool, now: Millis) -> Option<Millis> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let since = match *last {
            Some(held) if !input && held.watching == watching => held,
            _ => {
                let fresh = LastInput { at: now, watching };
                *last = Some(fresh);
                fresh
            }
        };
        drop(last);
        let rested = Duration::from_millis(now.0.saturating_sub(since.at.0));
        let (wanted, wait) = calm(watching, rested);
        if self.vm.snapshot().calm != wanted {
            tracing::debug!(calm = wanted, "watch party controls");
            self.vm.publish(WatchVm { calm: wanted });
        }
        wait.map(|wait| Millis(u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)))
    }
}
