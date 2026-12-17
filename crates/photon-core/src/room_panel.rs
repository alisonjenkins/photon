//! Which rooms the room list shows, and who is listed under a room's call.
//!
//! The room list is drawn by Bevy; the rules for when it shows and what a room's call lists
//! are the core's, so every frontend agrees on them.

use photon_api::rooms::RoomRow;

/// Whether the room list shows: while signed in, and in a call only when the window keeps room
/// for it beside the stage.
#[must_use]
pub const fn room_list_shown(signed_in: bool, in_call: bool, room_beside_call: bool) -> bool {
    signed_in && (!in_call || room_beside_call)
}

/// The names listed under a room with a call going: each person's display name, or the
/// local part of their id when they have none. Empty when no call is going.
#[must_use]
pub fn call_member_names(room: &RoomRow) -> Vec<String> {
    room.call
        .iter()
        .map(|person| person.name.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use photon_api::RoomId;
    use photon_api::rooms::{CallPerson, Membership, RoomKind, UnreadBadge};

    use super::*;

    fn room(id: &str, call: &[(&str, &str)]) -> RoomRow {
        let call: Vec<CallPerson> = call
            .iter()
            .map(|(user, name)| CallPerson {
                user: photon_api::UserId::new(*user),
                name: (*name).into(),
                avatar: None,
            })
            .collect();
        RoomRow {
            id: RoomId::new(id),
            name: id.into(),
            membership: Membership::Joined,
            kind: RoomKind::Room,
            unread: UnreadBadge::None,
            mentions: 0,
            avatar: None,
            call: call.into(),
            order_key: 0,
        }
    }

    #[test]
    fn the_room_list_stays_beside_a_call_when_the_window_has_room() {
        assert!(room_list_shown(true, false, false));
        assert!(room_list_shown(true, true, true));
        assert!(!room_list_shown(true, true, false));
        assert!(!room_list_shown(false, false, true));
    }

    #[test]
    fn the_call_lists_each_member_by_name_in_order() {
        let calling = room(
            "!c",
            &[("@ada:example.org", "Ada"), ("@grace:example.org", "grace")],
        );
        assert_eq!(call_member_names(&calling), ["Ada", "grace"]);
    }

    #[test]
    fn a_room_with_no_call_lists_nobody() {
        assert!(call_member_names(&room("!q", &[])).is_empty());
    }
}
