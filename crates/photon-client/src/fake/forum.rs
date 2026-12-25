//! Rooms used as a forum in the fake.

use super::FakeClient;
use super::FakeError;
use super::Operation;
use crate::RoomForum;
use crate::ThreadsPage;

impl FakeClient {
    /// Make `room_id` a forum.
    #[must_use]
    pub fn with_forum(self, room_id: &str) -> Self {
        self.state().forums.insert(room_id.to_owned());
        self
    }

    /// Whether `room_id` is a forum, and its first threads. The account may change it where it
    /// may edit the room.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    pub async fn forum(&self, room_id: &str) -> Result<RoomForum, FakeError> {
        let (on, may_change) = {
            let mut state = self.state();
            Self::check(&mut state, Operation::Forum)?;
            Self::signed_in(&state, Operation::Forum)?;
            let room = state.rooms.iter().find(|room| room.room_id == room_id);
            let room = room.ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
            (state.forums.contains(room_id), room.powers.edit_room)
        };
        let threads = if on {
            self.threads(room_id, false, None).await?
        } else {
            ThreadsPage::default()
        };
        Ok(RoomForum {
            on,
            may_change,
            threads,
        })
    }

    /// Make `room_id` a forum, or a chat again.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::SetForum`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_forum(&self, room_id: &str, on: bool) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SetForum)?;
        Self::signed_in(&state, Operation::SetForum)?;
        if on {
            state.forums.insert(room_id.to_owned());
        } else {
            state.forums.remove(room_id);
        }
        Ok(())
    }
}
