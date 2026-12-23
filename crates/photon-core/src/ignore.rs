//! Who the account ignores, served through `IgnoreApi` (spec 021 S9).
//!
//! Each change and each sign-out bumps a generation, so a read that a change overtook, which may
//! answer with the older list, is dropped, and so is an answer for an account signed out.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::ignore::IgnoredVm;
use photon_api::rooms::RoomsFailure;
use photon_api::{Observable, UserId};

use crate::request_ui_wake;

/// Who is ignored.
#[derive(Debug)]
pub struct IgnoreShared {
    vm: Observable<IgnoredVm>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    vm: IgnoredVm,
}

impl IgnoreShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(IgnoredVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<IgnoredVm> {
        &self.vm
    }

    /// Change the state with `change` and publish it, unless `change` says `None`.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> Option<T>) -> Option<T> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = change(&mut state)?;
        let shown = state.vm.clone();
        drop(state);
        self.vm.publish(shown);
        Some(changed)
    }

    /// The generation a read started now belongs to.
    pub fn reading(&self) -> u64 {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.generation
    }

    /// Start changing whether `user` is ignored. `None` while another change is going.
    pub fn changing(&self, user: UserId) -> Option<u64> {
        self.change(|state| {
            if state.vm.changing.is_some() {
                return None;
            }
            state.generation = state.generation.wrapping_add(1);
            state.vm.changing = Some(user);
            state.vm.failure = None;
            Some(state.generation)
        })
    }

    /// A read of `generation` ended.
    pub fn read(&self, generation: u64, answer: Result<Vec<String>, RoomsFailure>) {
        self.change(|state| {
            // A change going has the newer answer.
            (state.generation == generation && state.vm.changing.is_none())
                .then(|| state.take(answer))
        });
    }

    /// The change of `generation` ended, with the people then ignored.
    pub fn changed(&self, generation: u64, answer: Result<Vec<String>, RoomsFailure>) {
        self.change(|state| {
            (state.generation == generation).then(|| {
                state.vm.changing = None;
                // A read begun before the change ended may still answer with the older list.
                state.generation = state.generation.wrapping_add(1);
                state.take(answer);
            })
        });
    }

    /// The account signed out.
    pub fn clear(&self) {
        self.change(|state| {
            state.generation = state.generation.wrapping_add(1);
            state.vm = IgnoredVm::default();
            Some(())
        });
    }
}

impl State {
    fn take(&mut self, answer: Result<Vec<String>, RoomsFailure>) {
        match answer {
            Ok(people) => {
                let people: Arc<[UserId]> = people.into_iter().map(UserId::new).collect();
                self.vm.people = Some(people);
                self.vm.failure = None;
            }
            Err(failure) => self.vm.failure = Some(failure),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people(shared: &IgnoreShared) -> Option<Vec<String>> {
        let shown = shared.vm().snapshot();
        let people = shown.people.as_ref()?;
        Some(people.iter().map(ToString::to_string).collect())
    }

    fn eve() -> String {
        "@eve:example.org".to_owned()
    }

    #[test]
    fn a_read_overtaken_by_a_change_is_dropped() {
        let shared = IgnoreShared::new();
        let before = shared.reading();
        let change = shared.changing(UserId::new(eve()));
        let during = shared.reading();
        shared.read(before, Ok(Vec::new()));
        shared.read(during, Ok(Vec::new()));
        assert_eq!(people(&shared), None);
        shared.changed(change.unwrap_or_default(), Ok(vec![eve()]));
        shared.read(during, Ok(Vec::new()));
        assert_eq!(people(&shared), Some(vec![eve()]));
    }

    #[test]
    fn an_answer_for_an_account_signed_out_is_dropped() {
        let shared = IgnoreShared::new();
        let read = shared.reading();
        shared.clear();
        shared.read(read, Ok(vec![eve()]));
        assert_eq!(people(&shared), None);
    }

    #[test]
    fn a_failed_read_keeps_the_people_known() {
        let shared = IgnoreShared::new();
        shared.read(shared.reading(), Ok(vec![eve()]));
        shared.read(shared.reading(), Err(RoomsFailure::SessionEnded));
        assert_eq!(people(&shared), Some(vec![eve()]));
        let failure = shared.vm().snapshot().failure.clone();
        assert_eq!(failure, Some(RoomsFailure::SessionEnded));
    }
}
