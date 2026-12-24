//! Tells when everyone else has left the call of a direct chat (spec 021 B22), so it can end
//! by itself, as a phone call does.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::members::CallMembers;
use crate::runtime::{KeyClock, shared_clock};

/// How long the other person may be away before the call ends, so one whose client restarts
/// or changes networks finds it still there.
const GRACE_MS: u64 = 15_000;

/// Whether this device was left alone in the running call.
pub struct LeftAlone {
    state: Mutex<State>,
    clock: Mutex<Arc<dyn KeyClock + Send + Sync>>,
}

#[derive(Debug, Default)]
struct State {
    /// The call is one of a direct chat.
    direct: bool,
    /// Someone else was in the call since it started.
    had_company: bool,
    /// Nobody else is there now, after someone was.
    alone: bool,
    /// Counts the changes of `alone`, so a wait knows whether it is still about this time.
    round: u64,
}

/// One time of being left alone, to wait out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Round(u64);

impl Default for LeftAlone {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            clock: Mutex::new(shared_clock()),
        }
    }
}

impl LeftAlone {
    /// Time the wait by `clock` from now on.
    pub fn use_clock(&self, clock: Arc<dyn KeyClock + Send + Sync>) {
        *self.clock.lock().unwrap_or_else(PoisonError::into_inner) = clock;
    }

    /// A call starts, in a direct chat or not.
    pub fn starts(&self, direct: bool) {
        let mut state = self.state();
        state.set_alone(false);
        state.direct = direct;
        state.had_company = false;
    }

    /// Take in who is in the call. Returns the wait that starts when the last of the others
    /// just left a direct call. While this device's own link is down (`linked` is false),
    /// nobody has left: it cannot see them.
    pub fn see(&self, linked: bool, members: &CallMembers) -> Option<Round> {
        let mut state = self.state();
        let company = members.own.as_ref().is_some_and(|own| {
            let mut others = members.others.iter();
            others.any(|other| other.user_id != own.user_id)
        });
        let was = state.alone;
        let alone = linked && members.own.is_some() && !company && state.had_company;
        state.had_company |= linked && company;
        state.set_alone(alone);
        (alone && !was && state.direct).then_some(Round(state.round))
    }

    /// Wait out the grace. Returns whether nobody came back meanwhile.
    pub async fn stays(self: Arc<Self>, round: Round) -> bool {
        let clock = Arc::clone(&self.clock.lock().unwrap_or_else(PoisonError::into_inner));
        clock.sleep(GRACE_MS).await;
        let state = self.state();
        state.alone && Round(state.round) == round
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    const fn set_alone(&mut self, alone: bool) {
        if self.alone != alone {
            self.alone = alone;
            self.round = self.round.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use photon_platform::call_media::ParticipantId;

    use super::*;

    fn with(others: &[&str]) -> CallMembers {
        let id = |user: &str| ParticipantId {
            user_id: user.to_owned(),
            device_id: "D".to_owned(),
        };
        CallMembers {
            own: Some(id("@me:x")),
            others: others.iter().map(|user| id(user)).collect(),
        }
    }

    fn direct() -> LeftAlone {
        let alone = LeftAlone::default();
        alone.starts(true);
        alone
    }

    #[test]
    fn it_is_alone_once_the_last_other_person_left_and_says_so_once() {
        let call = direct();
        assert_eq!(call.see(true, &with(&["@bob:x"])), None);
        assert!(call.see(true, &with(&[])).is_some());
        assert_eq!(call.see(true, &with(&[])), None, "it is waiting already");
    }

    #[test]
    fn waiting_for_someone_to_answer_is_not_being_left_alone() {
        let call = direct();
        assert_eq!(call.see(true, &with(&[])), None);
    }

    #[test]
    fn this_users_other_device_is_no_company() {
        let call = direct();
        call.see(true, &with(&["@bob:x", "@me:x"]));
        assert!(call.see(true, &with(&["@me:x"])).is_some());
    }

    #[test]
    fn a_lost_link_hides_the_others_but_they_have_not_left() {
        let call = direct();
        call.see(true, &with(&["@bob:x"]));
        assert_eq!(call.see(false, &with(&[])), None);
        assert_eq!(call.see(true, &with(&["@bob:x"])), None);
        assert!(call.see(true, &with(&[])).is_some());
    }

    #[test]
    fn the_call_of_a_room_goes_on() {
        let call = LeftAlone::default();
        call.starts(false);
        call.see(true, &with(&["@bob:x"]));
        assert_eq!(call.see(true, &with(&[])), None);
    }
}
