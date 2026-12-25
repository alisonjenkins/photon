//! People timed out of rooms in the fake.

use super::FakeClient;
use super::FakeError;
use super::Operation;
use super::State;
use crate::Timeout;

/// The level of someone timed out: rooms of the fake allow nothing below 0.
const LOWERED: i64 = -1;

impl FakeClient {
    /// Everyone this account timed out.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::Timeouts`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn timeouts(&self) -> Result<Vec<Timeout>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Timeouts)?;
        Self::signed_in(&state, Operation::Timeouts)?;
        Ok(state.timeouts.clone())
    }

    /// End the timeouts that are over at `now`, and return those left.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::Timeouts`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn end_due_timeouts(&self, now: u64) -> Result<Vec<Timeout>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Timeouts)?;
        Self::signed_in(&state, Operation::Timeouts)?;
        let due: Vec<_> = state.timeouts.iter().filter(|one| one.until <= now).cloned().collect();
        for one in due {
            end(&mut state, &one.room_id, &one.user_id);
        }
        Ok(state.timeouts.clone())
    }
}

pub(super) fn start(state: &mut State, room_id: &str, user_id: &str, until: u64) {
    let own = level(state, room_id, user_id).map(|level| *level);
    let earlier = state.timeouts.iter().find(|one| is(one, room_id, user_id));
    // Someone timed out already gets back what they had before that.
    let before = earlier.map_or_else(|| own.filter(|level| *level != 0), |earlier| earlier.before);
    state.timeouts.retain(|one| !is(one, room_id, user_id));
    state.timeouts.push(Timeout {
        room_id: room_id.to_owned(),
        user_id: user_id.to_owned(),
        until,
        lowered: LOWERED,
        before,
    });
    if let Some(level) = level(state, room_id, user_id) {
        *level = LOWERED;
    }
}

pub(super) fn end(state: &mut State, room_id: &str, user_id: &str) {
    let Some(at) = state.timeouts.iter().position(|one| is(one, room_id, user_id)) else {
        return;
    };
    let timeout = state.timeouts.remove(at);
    if let Some(level) = level(state, room_id, user_id).filter(|level| **level == LOWERED) {
        *level = timeout.before.unwrap_or(0);
    }
}

fn is(timeout: &Timeout, room_id: &str, user_id: &str) -> bool {
    timeout.room_id == room_id && timeout.user_id == user_id
}

fn level<'a>(state: &'a mut State, room_id: &str, user_id: &str) -> Option<&'a mut i64> {
    let mut members = state.members.get_mut(room_id)?.iter_mut();
    let member = members.find(|member| member.user_id == user_id)?;
    Some(&mut member.power_level)
}
