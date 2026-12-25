//! Groups of people in the fake's rooms.

use super::FakeClient;
use super::FakeError;
use super::Operation;
use super::State;
use crate::Group;
use crate::RoomGroups;
use crate::groups::change;

impl FakeClient {
    /// Give `room_id` these groups, which the account may change if it moderates the room.
    #[must_use]
    pub fn with_groups(self, room_id: &str, groups: Vec<Group>) -> Self {
        self.state().groups.insert(room_id.to_owned(), groups);
        self
    }

    /// The groups of `room_id`.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::Groups`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn room_groups(&self, room_id: &str) -> Result<RoomGroups, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Groups)?;
        Self::signed_in(&state, Operation::Groups)?;
        Ok(groups_of(&state, room_id))
    }

    /// Put `user_id` in the group `name`, or take them out.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::Groups`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_in_group(
        &self,
        room_id: &str,
        user_id: &str,
        name: &str,
        within: bool,
    ) -> Result<RoomGroups, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Groups)?;
        Self::signed_in(&state, Operation::Groups)?;
        let groups = state.groups.entry(room_id.to_owned()).or_default();
        if let Err(error) = change(groups, user_id, name, within) {
            tracing::warn!(%error, "the fake's group is full");
        }
        Ok(groups_of(&state, room_id))
    }
}

fn groups_of(state: &State, room_id: &str) -> RoomGroups {
    let mut rooms = state.rooms.iter();
    RoomGroups {
        groups: state.groups.get(room_id).cloned().unwrap_or_default(),
        may_change: rooms.any(|room| room.room_id == room_id && room.powers.moderate),
    }
}
