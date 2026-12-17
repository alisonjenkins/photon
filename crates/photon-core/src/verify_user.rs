//! Who the verification panel offers to verify.
//!
//! In a direct message the panel can verify the other person instead of this account's other
//! sessions. Every frontend picks that person the same way.

use photon_api::rooms::{RoomKind, RoomRow};

/// The other person in the open direct message, whom the panel can offer to verify.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectPerson {
    pub room_id: String,
    pub name: String,
}

/// The person to offer, given the id of the room that is open (if any) and the room list: the
/// open room's name when it is a direct message, otherwise nobody.
#[must_use]
pub fn direct_person(open_room: Option<&str>, rooms: &[RoomRow]) -> Option<DirectPerson> {
    let open_room = open_room?;
    rooms
        .iter()
        .find(|room| room.id.as_str() == open_room && room.kind == RoomKind::Direct)
        .map(|room| DirectPerson {
            room_id: room.id.as_str().to_owned(),
            name: room.name.to_string(),
        })
}
