//! The people this account timed out of rooms, and when each may write again.
//!
//! Signing out bumps a session number, so an answer for an account signed out is dropped.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use futures_util::lock::Mutex as Turn;
use photon_api::RoomId;
use photon_api::UserId;
use photon_client::Moderation;
use photon_client::Timeout;

use crate::members::MembersShared;
use crate::moderation::ModerationShared;
use crate::moderation::TimedOut;
use crate::scheduled::ScheduledShared;
use crate::scheduled::times;

/// How long to wait before asking again for what did not work.
const AGAIN_MS: u64 = 60_000;

/// Who is timed out, as last known.
#[derive(Debug)]
pub struct TimeoutsShared {
    /// Held over each change: the list is written back whole.
    pub turn: Turn<()>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    session: u64,
    people: Vec<Timeout>,
    /// Nothing is ended before this time.
    not_before: u64,
}

impl TimeoutsShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            turn: Turn::new(()),
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The session work belongs to.
    pub fn session(&self) -> u64 {
        self.state().session
    }

    /// When the next timeout is to be ended.
    pub fn next(&self) -> Option<u64> {
        let state = self.state();
        let next = state.people.iter().map(|one| one.until).min();
        let not_before = state.not_before;
        drop(state);
        next.map(|next| next.max(not_before))
    }

    /// Ending those due at `now` did not work for all.
    pub fn try_later(&self, session: u64, now: u64) {
        let mut state = self.state();
        if state.session == session {
            state.not_before = now.saturating_add(AGAIN_MS);
        }
    }

    /// Take `people` as the list, if `session` still lasts; returns the one before it.
    fn replace(&self, session: u64, people: Vec<Timeout>) -> Option<Vec<Timeout>> {
        let mut state = self.state();
        (state.session == session).then(|| std::mem::replace(&mut state.people, people))
    }

    /// The timeout of `user` in `room`.
    fn of(&self, room: &RoomId, user: &UserId) -> Option<Timeout> {
        let state = self.state();
        let mut people = state.people.iter();
        let found = people
            .find(|one| one.room_id == room.as_str() && one.user_id == user.as_str())
            .cloned();
        drop(state);
        found
    }

    /// The account signed out.
    pub fn clear(&self) {
        let mut state = self.state();
        *state = State {
            session: state.session.wrapping_add(1),
            ..State::default()
        };
    }
}

/// The timeouts, and what shows them.
#[derive(Debug, Clone)]
pub struct Following {
    pub timeouts: Arc<TimeoutsShared>,
    pub moderation: Arc<ModerationShared>,
    pub members: Arc<MembersShared>,
    pub scheduled: Arc<ScheduledShared>,
}

impl Following {
    /// The timeout of `user` in `room`, for their card.
    pub fn of(&self, room: &RoomId, user: &UserId) -> Option<TimedOut> {
        let one = self.timeouts.of(room, user)?;
        Some(TimedOut {
            until: times::when(one.until, &self.scheduled.clock()).into(),
            lowered: one.lowered,
            before: one.before,
        })
    }

    /// `people` are timed out, as asked in `session`: the card and the open member list follow.
    pub fn known(&self, session: u64, people: Vec<Timeout>) {
        let now = people.clone();
        let Some(earlier) = self.timeouts.replace(session, people) else {
            return;
        };
        let level = |one: &Timeout, level: i64| {
            let room = RoomId::new(one.room_id.as_str());
            let user = UserId::new(one.user_id.as_str());
            self.members.moderated(&room, &user, &Moderation::SetLevel(level));
        };
        let same = |one: &Timeout, other: &Timeout| {
            one.room_id == other.room_id && one.user_id == other.user_id
        };
        for over in earlier.iter().filter(|one| !now.iter().any(|other| same(one, other))) {
            level(over, over.before.unwrap_or(0));
        }
        for new in now.iter().filter(|one| !earlier.iter().any(|other| same(one, other))) {
            level(new, new.lowered);
        }
        self.moderation.timed_out(|room, user| self.of(room, user));
    }
}
