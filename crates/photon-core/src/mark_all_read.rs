//! The run that marks the listed rooms read, served through `MarkAllReadApi`.
//!
//! Signing out bumps a generation, so a run for the account before stops at its next room and
//! leaves the next account's state alone.

use std::sync::{Mutex, MutexGuard, PoisonError};

use photon_api::Observable;
use photon_api::mark_all_read::MarkAllReadVm;
use photon_api::rooms::RoomsFailure;

use crate::request_ui_wake;

/// The run that marks the listed rooms read.
#[derive(Debug)]
pub struct MarkAllReadShared {
    vm: Observable<MarkAllReadVm>,
    generation: Mutex<u64>,
}

impl MarkAllReadShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(MarkAllReadVm::default(), request_ui_wake),
            generation: Mutex::new(0),
        }
    }

    pub const fn vm(&self) -> &Observable<MarkAllReadVm> {
        &self.vm
    }

    fn generation(&self) -> MutexGuard<'_, u64> {
        self.generation.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Start a run: the generation it belongs to, or `None` while one is going.
    pub fn begin(&self) -> Option<u64> {
        let generation = self.generation();
        if self.vm.snapshot().busy {
            return None;
        }
        self.vm.publish(MarkAllReadVm {
            busy: true,
            failure: None,
        });
        Some(*generation)
    }

    /// Whether the run of `generation` is still for the account signed in.
    pub fn goes_on(&self, generation: u64) -> bool {
        *self.generation() == generation
    }

    /// The run of `generation` ended, with why a room was not marked.
    pub fn ended(&self, generation: u64, failure: Option<RoomsFailure>) {
        let now = self.generation();
        if *now == generation {
            self.vm.publish(MarkAllReadVm {
                busy: false,
                failure,
            });
        }
    }

    /// The account signed out.
    pub fn clear(&self) {
        let mut generation = self.generation();
        *generation = generation.wrapping_add(1);
        drop(generation);
        if *self.vm.snapshot() != MarkAllReadVm::default() {
            self.vm.publish(MarkAllReadVm::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_run_at_a_time() {
        let shared = MarkAllReadShared::new();
        assert_eq!(shared.begin(), Some(0));
        assert_eq!(shared.begin(), None);
        shared.ended(0, Some(RoomsFailure::SessionEnded));
        assert!(shared.vm().snapshot().failure.is_some());
        assert_eq!(shared.begin(), Some(0));
        assert_eq!(shared.vm().snapshot().failure, None);
    }

    #[test]
    fn a_run_from_before_signing_out_stops_and_changes_nothing() {
        let shared = MarkAllReadShared::new();
        assert_eq!(shared.begin(), Some(0));
        shared.clear();
        assert!(!shared.goes_on(0));
        shared.ended(0, Some(RoomsFailure::SessionEnded));
        assert_eq!(*shared.vm().snapshot(), MarkAllReadVm::default());
        assert_eq!(shared.begin(), Some(1));
    }
}
