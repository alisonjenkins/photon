//! The people of one room, remembered while something shows them.
//!
//! The SDK reads a member from the store in several queries, and a busy room asks for the same
//! people again with every message, reaction and receipt. This reads each once, and forgets them
//! when the room's members change.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use matrix_sdk::Room;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::UserId;
use matrix_sdk_base::RoomMembersUpdate;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::TryRecvError;

/// What a room shows of someone in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownMember {
    /// The name they set in the room, if any.
    pub display_name: Option<String>,
    /// Whether someone else in the room has the same name.
    pub ambiguous: bool,
    /// The address of their picture.
    pub avatar: Option<String>,
}

impl KnownMember {
    /// `user_id` as the store has them; `None` when they were never seen in `room`.
    pub async fn read(room: &Room, user_id: &UserId) -> Result<Option<Self>, matrix_sdk::Error> {
        let member = room.get_member_no_sync(user_id).await?;
        Ok(member.map(|member| Self {
            display_name: member.display_name().map(ToOwned::to_owned),
            ambiguous: member.name_ambiguous(),
            avatar: member.avatar_url().map(ToString::to_string),
        }))
    }
}

/// The people of one room who were asked for, as the store had them.
#[derive(Debug)]
pub struct KnownMembers {
    room: Room,
    changes: broadcast::Receiver<RoomMembersUpdate>,
    /// `None` for someone the store does not know.
    members: HashMap<OwnedUserId, Option<KnownMember>>,
}

impl KnownMembers {
    pub fn new(room: Room) -> Self {
        // The SDK says what changed after the store has it. Heard from here on, so nothing read
        // later can be out of date unnoticed.
        let changes = room.room_member_updates_sender.subscribe();
        Self {
            room,
            changes,
            members: HashMap::new(),
        }
    }

    pub const fn room(&self) -> &Room {
        &self.room
    }

    /// `user_id` as the store has them now; `None` when they were never seen in the room.
    ///
    /// # Errors
    /// The store could not be read. That is not remembered.
    pub async fn get(
        &mut self,
        user_id: &UserId,
    ) -> Result<Option<&KnownMember>, matrix_sdk::Error> {
        self.forget_changed();
        let member = match self.members.entry(user_id.to_owned()) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(place) => place.insert(KnownMember::read(&self.room, user_id).await?),
        };
        Ok(member.as_ref())
    }

    /// Forgets everyone once anyone changed: a new name can make someone else's ambiguous.
    fn forget_changed(&mut self) {
        loop {
            match self.changes.try_recv() {
                Ok(RoomMembersUpdate::Partial { user_ids, .. }) if user_ids.is_empty() => {
                    // Only what people may do in the room changed.
                }
                Ok(_) | Err(TryRecvError::Lagged(_)) => self.members.clear(),
                Err(TryRecvError::Empty | TryRecvError::Closed) => return,
            }
        }
    }
}
