//! How a room row reads: its name, and what is unread in it.
//!
//! Every frontend words a row the same way, so a screen reader hears the same line wherever
//! the list is drawn.

use photon_api::rooms::{Membership, RoomRow, UnreadBadge};
use photon_text::tr;

/// The text of one row: the name, then the unread count when there is one, or "unread" for
/// messages that do not notify.
#[must_use]
pub fn row_label(room: &RoomRow) -> String {
    let unread = badge_count(room.unread).max(room.mentions);
    if unread == 0 {
        if is_unread(room) {
            tr!("{name}  (unread)", name = room.name)
        } else {
            room.name.to_string()
        }
    } else if room.mentions > 0 {
        tr!("{name}  ({unread} unread, mentioned)", name = room.name, unread = unread)
    } else {
        tr!("{name}  ({unread} unread)", name = room.name, unread = unread)
    }
}

/// The count a badge shows: 0 for none or a dot.
#[must_use]
pub const fn badge_count(badge: UnreadBadge) -> u32 {
    match badge {
        UnreadBadge::Count(count) => count,
        UnreadBadge::None | UnreadBadge::Dot => 0,
    }
}

/// Whether a room has anything new, notifying or not.
#[must_use]
pub fn is_unread(room: &RoomRow) -> bool {
    room.unread != UnreadBadge::None || room.mentions > 0
}

/// Whether marking `room` read changes anything: an invite waits on an answer instead.
#[must_use]
pub fn can_be_marked(room: &RoomRow) -> bool {
    room.membership == Membership::Joined && is_unread(room)
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_api::RoomId;

    fn room(name: &str, unread: UnreadBadge, mentions: u32) -> RoomRow {
        RoomRow {
            unread,
            mentions,
            ..RoomRow::new(RoomId::new(name), name)
        }
    }

    #[test]
    fn a_read_room_is_just_its_name() {
        assert_eq!(row_label(&room("read", UnreadBadge::None, 0)), "read");
        assert!(!is_unread(&room("read", UnreadBadge::None, 0)));
    }

    #[test]
    fn a_count_is_shown_after_the_name() {
        let row = room("busy", UnreadBadge::Count(3), 0);
        assert_eq!(row_label(&row), "busy  (3 unread)");
        assert!(is_unread(&row));
    }

    #[test]
    fn a_room_with_messages_that_do_not_notify_still_reads_as_unread() {
        let quiet = room("quiet", UnreadBadge::Dot, 0);
        assert_eq!(row_label(&quiet), "quiet  (unread)");
        assert!(is_unread(&quiet));
    }

    #[test]
    fn a_mention_the_server_could_not_count_still_shows_a_count() {
        let encrypted = room("e2ee", UnreadBadge::Dot, 1);
        assert_eq!(row_label(&encrypted), "e2ee  (1 unread, mentioned)");
        let counted = room("both", UnreadBadge::Count(5), 2);
        assert_eq!(row_label(&counted), "both  (5 unread, mentioned)");
    }

    #[test]
    fn a_dot_has_no_count() {
        assert_eq!(badge_count(UnreadBadge::None), 0);
        assert_eq!(badge_count(UnreadBadge::Dot), 0);
        assert_eq!(badge_count(UnreadBadge::Count(7)), 7);
    }
}
