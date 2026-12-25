//! Which pictures are covered, served through `ShowMediaApi` (spec 021 S9).
//!
//! Each change and each sign-out bumps a generation, so a read that a change overtook is
//! dropped, and so is an answer for an account signed out.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::rooms::RoomsFailure;
use photon_api::show_media::{ShowMedia, ShowMediaVm};
use photon_api::{Observable, UserId};

use crate::request_ui_wake;

/// The choice as the privacy page shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    /// `None` until it is known.
    pub now: Option<ShowMedia>,
    /// The homeserver is being asked to change it to `now`.
    pub busy: bool,
    /// Why the last read or change did not work.
    pub failure: Option<RoomsFailure>,
}

/// Which pictures are covered.
#[derive(Debug)]
pub struct ShowMediaShared {
    vm: Observable<ShowMediaVm>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    choice: Choice,
    /// What the homeserver last had, to go back to when a change fails.
    before: Option<ShowMedia>,
    vm: ShowMediaVm,
}

impl ShowMediaShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(ShowMediaVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<ShowMediaVm> {
        &self.vm
    }

    pub fn choice(&self) -> Choice {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.choice.clone()
    }

    /// Change the state with `change` and publish it, unless `change` says `None`.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> Option<T>) -> Option<T> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = change(&mut state)?;
        state.vm.choice = state.choice.now;
        let shown = state.vm.clone();
        drop(state);
        if *self.vm.snapshot() != shown {
            self.vm.publish(shown);
        }
        Some(changed)
    }

    /// A read for the account `me` starts; the generation it belongs to.
    pub fn reading(&self, me: &UserId) -> u64 {
        self.change(|state| {
            state.vm.me = Some(me.clone());
            Some(state.generation)
        })
        .unwrap_or_default()
    }

    /// Start changing the choice, which holds at once. `None` while another change is going, and
    /// until the choice is known.
    pub fn changing(&self, choice: ShowMedia) -> Option<u64> {
        self.change(|state| {
            if state.choice.busy {
                return None;
            }
            state.before = Some(state.choice.now?);
            state.generation = state.generation.wrapping_add(1);
            state.choice = Choice {
                now: Some(choice),
                busy: true,
                failure: None,
            };
            Some(state.generation)
        })
    }

    /// The read of `generation` ended. A failed one keeps what was known.
    pub fn read(&self, generation: u64, answer: Result<ShowMedia, RoomsFailure>) {
        self.change(|state| {
            if state.generation != generation || state.choice.busy {
                return None;
            }
            match answer {
                Ok(choice) => {
                    state.choice = Choice {
                        now: Some(choice),
                        ..Choice::default()
                    };
                }
                Err(failure) => state.choice.failure = Some(failure),
            }
            Some(())
        });
    }

    /// The change of `generation` ended. A failed one goes back to the choice before.
    pub fn changed(&self, generation: u64, failure: Option<RoomsFailure>) {
        self.change(|state| {
            if state.generation != generation {
                return None;
            }
            // A read begun before the change ended may still answer with the older choice.
            state.generation = state.generation.wrapping_add(1);
            if failure.is_some() {
                state.choice.now = state.before;
            }
            state.choice.busy = false;
            state.choice.failure = failure;
            Some(())
        });
    }

    /// Uncover the picture `key`.
    pub fn show(&self, key: Arc<str>) {
        self.change(|state| {
            Arc::make_mut(&mut state.vm.asked)
                .insert(key)
                .then_some(())
        });
    }

    /// The account signed out.
    pub fn clear(&self) {
        self.change(|state| {
            *state = State {
                generation: state.generation.wrapping_add(1),
                ..State::default()
            };
            Some(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> UserId {
        UserId::new("@alice:example.org")
    }

    fn known(choice: ShowMedia) -> ShowMediaShared {
        let shared = ShowMediaShared::new();
        shared.read(shared.reading(&me()), Ok(choice));
        shared
    }

    #[test]
    fn a_change_holds_at_once_and_goes_back_when_refused() {
        let shared = known(ShowMedia::Private);
        let change = shared.changing(ShowMedia::Never).unwrap_or_default();
        assert_eq!(shared.vm().snapshot().choice, Some(ShowMedia::Never));
        assert_eq!(shared.changing(ShowMedia::Always), None);
        shared.changed(change, Some(RoomsFailure::SessionEnded));
        assert_eq!(shared.vm().snapshot().choice, Some(ShowMedia::Private));
        assert!(shared.choice().failure.is_some());
    }

    #[test]
    fn a_read_overtaken_by_a_change_is_dropped() {
        let shared = known(ShowMedia::Always);
        let before = shared.reading(&me());
        let change = shared.changing(ShowMedia::Never).unwrap_or_default();
        let during = shared.reading(&me());
        shared.read(before, Ok(ShowMedia::Always));
        shared.read(during, Ok(ShowMedia::Always));
        shared.changed(change, None);
        shared.read(during, Ok(ShowMedia::Always));
        assert_eq!(shared.choice().now, Some(ShowMedia::Never));
    }

    #[test]
    fn signing_out_covers_everything_again() {
        let shared = known(ShowMedia::Always);
        shared.show(Arc::from("mxc://example.org/a"));
        let read = shared.reading(&me());
        shared.clear();
        shared.read(read, Ok(ShowMedia::Always));
        assert_eq!(*shared.vm().snapshot(), ShowMediaVm::default());
    }
}
