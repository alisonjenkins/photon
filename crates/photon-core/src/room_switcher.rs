//! How a room reads in the room switcher: its row label, marked when the call is in it.
//!
//! The switcher names rooms the same way the room list does, plus a mark on the room the call
//! is in, so a screen reader hears the same words in both places.

use photon_api::rooms::RoomRow;

use crate::room_label::row_label;

/// A row's text: the room list's label, marked when the call is in that room.
#[must_use]
pub fn switcher_label(room: &RoomRow, call_room: Option<&str>) -> String {
    let label = row_label(room);
    if call_room == Some(room.id.as_str()) {
        format!("{label}  (in call)")
    } else {
        label
    }
}

#[cfg(test)]
mod tests {
    use photon_api::RoomId;
    use photon_api::rooms::{Membership, RoomKind, UnreadBadge};

    use super::*;

    fn room(id: &str) -> RoomRow {
        RoomRow {
            id: RoomId::new(id),
            name: id.trim_start_matches('!').into(),
            membership: Membership::Joined,
            kind: RoomKind::Room,
            unread: UnreadBadge::None,
            mentions: 0,
            avatar: None,
            call: [].into(),
            order_key: 0,
        }
    }

    #[test]
    fn the_calls_room_is_marked() {
        assert_eq!(switcher_label(&room("!a"), Some("!a")), "a  (in call)");
        assert_eq!(switcher_label(&room("!b"), Some("!a")), "b");
        assert_eq!(switcher_label(&room("!b"), None), "b");
    }

    #[test]
    fn the_mark_goes_after_the_unread_count() {
        let mut busy = room("!a");
        busy.unread = UnreadBadge::Count(2);
        assert_eq!(
            switcher_label(&busy, Some("!a")),
            "a  (2 unread)  (in call)"
        );
    }
}
