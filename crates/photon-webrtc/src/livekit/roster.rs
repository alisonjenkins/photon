//! Who is in the room, as the SFU's participant updates tell it.
//!
//! The SFU sends a `ParticipantUpdate` whenever anything about a participant changes: a
//! track published, muted or unpublished, metadata, permissions. Each one carries the
//! participant as `Active`, so the update alone cannot say whether someone arrived. This
//! turns the stream of updates into the joins and leaves it actually describes: a join the
//! first time a sid is seen active, a leave when a known sid disconnects, and nothing for
//! the updates in between. That includes this device's own participant, whose updates
//! arrive on every own track change.

use std::collections::HashSet;

use livekit_protocol::ParticipantInfo;
use livekit_protocol::participant_info::State;

/// What one participant update means for the room's membership.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Joined,
    Left,
}

/// The sids the room has announced as joined and not yet as left.
#[derive(Debug, Default)]
pub struct Roster {
    present: HashSet<String>,
}

impl Roster {
    /// A roster that already knows these participants, such as the ones the join response
    /// listed, so their first update is not taken for an arrival.
    pub fn knowing<'a>(participants: impl IntoIterator<Item = &'a ParticipantInfo>) -> Self {
        Self {
            present: participants.into_iter().map(|p| p.sid.clone()).collect(),
        }
    }

    /// Fold one participant update in, saying whether it is a join or a leave.
    pub fn update(&mut self, participant: &ParticipantInfo) -> Option<Change> {
        if participant.state == i32::from(State::Disconnected) {
            return self.present.remove(&participant.sid).then_some(Change::Left);
        }
        if participant.state == i32::from(State::Active) {
            return self
                .present
                .insert(participant.sid.clone())
                .then_some(Change::Joined);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Change, Roster};
    use livekit_protocol::ParticipantInfo;
    use livekit_protocol::participant_info::State;

    fn info(sid: &str, state: State) -> ParticipantInfo {
        ParticipantInfo {
            sid: sid.to_owned(),
            identity: format!("@{sid}:x:DEV"),
            state: i32::from(state),
            ..ParticipantInfo::default()
        }
    }

    #[test]
    fn a_participant_joins_once_however_many_updates_follow() {
        let mut roster = Roster::default();
        assert_eq!(roster.update(&info("PA_me", State::Active)), Some(Change::Joined));
        // Mute, unmute, camera off and on: each is an update for an active participant.
        for _ in 0..4 {
            assert_eq!(roster.update(&info("PA_me", State::Active)), None);
        }
    }

    #[test]
    fn participants_from_the_join_response_are_not_joined_again() {
        let peer = info("PA_peer", State::Active);
        let mut roster = Roster::knowing([&peer]);
        assert_eq!(roster.update(&peer), None);
    }

    #[test]
    fn a_leave_is_reported_once_and_a_rejoin_joins_again() {
        let mut roster = Roster::default();
        roster.update(&info("PA_peer", State::Active));
        assert_eq!(roster.update(&info("PA_peer", State::Disconnected)), Some(Change::Left));
        assert_eq!(roster.update(&info("PA_peer", State::Disconnected)), None);
        assert_eq!(roster.update(&info("PA_peer", State::Active)), Some(Change::Joined));
    }

    #[test]
    fn an_unknown_participant_leaving_is_not_a_leave() {
        let mut roster = Roster::default();
        assert_eq!(roster.update(&info("PA_ghost", State::Disconnected)), None);
    }

    #[test]
    fn joining_and_joined_states_are_not_arrivals_yet() {
        let mut roster = Roster::default();
        assert_eq!(roster.update(&info("PA_peer", State::Joining)), None);
        assert_eq!(roster.update(&info("PA_peer", State::Joined)), None);
        assert_eq!(roster.update(&info("PA_peer", State::Active)), Some(Change::Joined));
    }
}
