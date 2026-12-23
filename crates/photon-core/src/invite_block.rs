//! Whether invites are refused, for the privacy page (spec 021 S9).
//!
//! Each change and each sign-out bumps a generation, so a read that a change overtook is
//! dropped, and so is an answer for an account signed out.

use std::sync::{Mutex, MutexGuard, PoisonError};

use photon_api::rooms::RoomsFailure;

/// What the page's switch shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InviteBlock {
    pub offer: Offer,
    /// The homeserver is being asked to change it to [`Offer::Now`]'s value.
    pub busy: bool,
    /// Why the last read or change did not work.
    pub failure: Option<RoomsFailure>,
}

/// Whether there is a switch, and how it stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Offer {
    /// The homeserver has not said.
    #[default]
    Unknown,
    /// The homeserver cannot refuse invites.
    Missing,
    Now(bool),
}

/// The last known state.
#[derive(Debug, Default)]
pub struct InviteBlockShared(Mutex<State>);

#[derive(Debug, Default)]
struct State {
    generation: u64,
    shown: InviteBlock,
}

impl InviteBlockShared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn shown(&self) -> InviteBlock {
        self.state().shown.clone()
    }

    /// The generation a read started now belongs to.
    pub fn reading(&self) -> u64 {
        self.state().generation
    }

    /// Start changing the switch to `block`, which shows at once. `None` while another change is
    /// going, or when there is no switch.
    pub fn changing(&self, block: bool) -> Option<u64> {
        let mut state = self.state();
        if state.shown.busy || !matches!(state.shown.offer, Offer::Now(_)) {
            return None;
        }
        state.generation = state.generation.wrapping_add(1);
        state.shown = InviteBlock {
            offer: Offer::Now(block),
            busy: true,
            failure: None,
        };
        Some(state.generation)
    }

    /// A read of `generation` ended: `None` inside means the homeserver does not offer it.
    pub fn read(&self, generation: u64, answer: Result<Option<bool>, RoomsFailure>) {
        let mut state = self.state();
        if state.generation != generation || state.shown.busy {
            return;
        }
        match answer {
            Ok(blocked) => {
                state.shown = InviteBlock {
                    offer: blocked.map_or(Offer::Missing, Offer::Now),
                    ..InviteBlock::default()
                };
            }
            Err(failure) => state.shown.failure = Some(failure),
        }
    }

    /// The change of `generation` to `block` ended. A failed one puts the switch back.
    pub fn changed(&self, generation: u64, block: bool, failure: Option<RoomsFailure>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        // A read begun before the change ended may still answer with the older choice.
        state.generation = state.generation.wrapping_add(1);
        state.shown = InviteBlock {
            offer: Offer::Now(block == failure.is_none()),
            busy: false,
            failure,
        };
    }

    /// The account signed out.
    pub fn clear(&self) {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        state.shown = InviteBlock::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_change_puts_the_switch_back_either_way() {
        for before in [true, false] {
            let shared = InviteBlockShared::default();
            shared.read(shared.reading(), Ok(Some(before)));
            let change = shared.changing(!before).unwrap_or_default();
            assert_eq!(shared.shown().offer, Offer::Now(!before));
            shared.changed(change, !before, Some(RoomsFailure::SessionEnded));
            assert_eq!(shared.shown().offer, Offer::Now(before));
            assert!(shared.shown().failure.is_some());
        }
    }

    #[test]
    fn a_read_overtaken_by_a_change_is_dropped() {
        let shared = InviteBlockShared::default();
        shared.read(shared.reading(), Ok(Some(false)));
        let before = shared.reading();
        let change = shared.changing(true).unwrap_or_default();
        let during = shared.reading();
        shared.read(before, Ok(Some(false)));
        shared.read(during, Ok(Some(false)));
        shared.changed(change, true, None);
        shared.read(during, Ok(Some(false)));
        assert_eq!(shared.shown().offer, Offer::Now(true));
    }

    #[test]
    fn there_is_nothing_to_change_until_the_homeserver_offers_it() {
        let shared = InviteBlockShared::default();
        assert_eq!(shared.changing(true), None);
        shared.read(shared.reading(), Ok(None));
        assert_eq!(shared.shown().offer, Offer::Missing);
        assert_eq!(shared.changing(true), None);
    }

    #[test]
    fn an_answer_for_an_account_signed_out_is_dropped() {
        let shared = InviteBlockShared::default();
        let read = shared.reading();
        shared.clear();
        shared.read(read, Ok(Some(true)));
        assert_eq!(shared.shown(), InviteBlock::default());
    }
}
