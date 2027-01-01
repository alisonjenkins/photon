//! Who is in the room, as the SFU's participant updates tell it.
//!
//! The SFU sends a `ParticipantUpdate` whenever anything about a participant changes: a
//! track published, muted or unpublished, metadata, permissions. Each one carries the
//! participant as `Active`, so the update alone cannot say whether someone arrived. This
//! turns the stream of updates into the joins and leaves it actually describes: a join the
//! first time a sid is seen active, a leave when a known sid disconnects, and nothing for
//! the updates in between. That includes this device's own participant, whose updates
//! arrive on every own track change.

use std::collections::HashMap;

use livekit_protocol::ParticipantInfo;
use livekit_protocol::participant_info::State;

/// What one participant update means for the room's membership.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Joined,
    Left,
}

/// Who the room has announced as joined and not yet as left.
#[derive(Debug, Default)]
pub struct Roster {
    /// Participant sid -> identity.
    present: HashMap<String, String>,
    /// Our own sid, which the SFU sends updates for as well.
    me: String,
}

impl Roster {
    /// A roster that already knows these participants, such as the ones the join response
    /// listed, so their first update is not taken for an arrival.
    pub fn knowing<'a>(participants: impl IntoIterator<Item = &'a ParticipantInfo>) -> Self {
        Self {
            present: participants
                .into_iter()
                .map(|p| (p.sid.clone(), p.identity.clone()))
                .collect(),
            me: String::new(),
        }
    }

    /// This roster as kept by the participant `sid`.
    #[must_use]
    pub fn kept_by(mut self, sid: String) -> Self {
        self.me = sid;
        self
    }

    /// Our own sid.
    #[must_use]
    pub fn me(&self) -> &str {
        &self.me
    }

    /// How many participants there are besides ourselves.
    #[must_use]
    pub fn others(&self) -> usize {
        self.present.keys().filter(|sid| **sid != self.me).count()
    }

    /// Fold one participant update in, saying whether it is a join or a leave.
    pub fn update(&mut self, participant: &ParticipantInfo) -> Option<Change> {
        if participant.state == i32::from(State::Disconnected) {
            return self.present.remove(&participant.sid).map(|_| Change::Left);
        }
        if participant.state == i32::from(State::Active) {
            return self
                .present
                .insert(participant.sid.clone(), participant.identity.clone())
                .is_none()
                .then_some(Change::Joined);
        }
        None
    }

    /// Updates saying that whoever is missing from `everybody` has left. The SFU does not say so
    /// of those who left while it could not reach us.
    #[must_use]
    pub fn gone_from(&self, everybody: &[ParticipantInfo]) -> Vec<ParticipantInfo> {
        self.present
            .iter()
            .filter(|(sid, _)| **sid != self.me && !everybody.iter().any(|p| p.sid == **sid))
            .map(|(sid, identity)| ParticipantInfo {
                sid: sid.clone(),
                identity: identity.clone(),
                state: State::Disconnected.into(),
                ..ParticipantInfo::default()
            })
            .collect()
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
    fn whoever_is_missing_from_a_full_list_has_left() {
        let (stays, leaves) = (info("PA_a", State::Active), info("PA_b", State::Active));
        let mut roster = Roster::knowing([&stays, &leaves]).kept_by("PA_me".to_owned());
        roster.update(&info("PA_me", State::Active));

        let gone = roster.gone_from(&[stays]);
        let identities: Vec<_> = gone.iter().map(|p| &p.identity).collect();
        assert_eq!(identities, [&leaves.identity]);
        let changes: Vec<_> = gone.iter().map(|p| roster.update(p)).collect();
        assert_eq!(changes, [Some(Change::Left)]);
    }

    #[test]
    fn our_own_updates_do_not_count_us_among_the_others() {
        let peer = info("PA_peer", State::Active);
        let mut roster = Roster::knowing([&peer]).kept_by("PA_me".to_owned());
        assert_eq!(roster.others(), 1);
        roster.update(&info("PA_me", State::Active));
        assert_eq!(roster.others(), 1);
        roster.update(&info("PA_late", State::Active));
        assert_eq!(roster.others(), 2);
        roster.update(&info("PA_peer", State::Disconnected));
        assert_eq!(roster.others(), 1);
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
