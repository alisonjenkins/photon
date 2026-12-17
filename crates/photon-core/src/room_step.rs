//! Moving to the next or previous room from the one that is open.
//!
//! Every frontend steps through the list the same way: in list order, stopping at either end,
//! and the unread steps skipping rooms with nothing new.

use photon_api::rooms::RoomRow;

use crate::room_label::is_unread;

/// A move to another room from anywhere in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomStep {
    Previous,
    Next,
    /// The nearest room above with unread messages.
    PreviousUnread,
    /// The nearest room below with unread messages.
    NextUnread,
}

/// The room `step` opens from the `open` room, in room-list order, or `None` when there is
/// none that way.
///
/// With no room open (or one the list does not show), Next starts at the top and Previous at
/// the bottom. Moving past either end stops there, like Discord and Slack.
#[must_use]
pub fn step_room<'a, R: std::borrow::Borrow<RoomRow>>(
    rooms: &'a [R],
    open: Option<&str>,
    step: RoomStep,
) -> Option<&'a RoomRow> {
    let current = open.and_then(|id| {
        rooms
            .iter()
            .position(|room| room.borrow().id.as_str() == id)
    });
    let unread = |room: &&R| is_unread(room.borrow());
    let found = match (step, current) {
        (RoomStep::Next, None) => rooms.first(),
        (RoomStep::Previous, None) => rooms.last(),
        (RoomStep::Next, Some(at)) => rooms.get(at.saturating_add(1)),
        (RoomStep::Previous, Some(at)) => at.checked_sub(1).and_then(|at| rooms.get(at)),
        (RoomStep::NextUnread, at) => {
            let from = at.map_or(0, |at| at.saturating_add(1));
            rooms.iter().skip(from).find(unread)
        }
        (RoomStep::PreviousUnread, at) => {
            let before = at.unwrap_or(rooms.len());
            rooms.iter().take(before).rev().find(unread)
        }
    };
    found.map(std::borrow::Borrow::borrow)
}

#[cfg(test)]
mod tests {
    use photon_api::RoomId;
    use photon_api::rooms::{Membership, RoomKind, UnreadBadge};

    use super::*;

    fn room(id: &str, unread: u32) -> RoomRow {
        RoomRow {
            id: RoomId::new(id),
            name: id.into(),
            membership: Membership::Joined,
            kind: RoomKind::Room,
            unread: if unread > 0 {
                UnreadBadge::Count(unread)
            } else {
                UnreadBadge::None
            },
            mentions: 0,
            avatar: None,
            call: [].into(),
            order_key: 0,
        }
    }

    fn id(found: Option<&RoomRow>) -> Option<String> {
        Some(found?.id.to_string())
    }

    #[test]
    fn previous_and_next_step_through_the_list_and_stop_at_its_ends() {
        let rooms = [room("a", 0), room("b", 0), room("c", 0)];
        assert_eq!(
            id(step_room(&rooms, Some("b"), RoomStep::Next)),
            Some("c".to_owned())
        );
        assert_eq!(
            id(step_room(&rooms, Some("b"), RoomStep::Previous)),
            Some("a".to_owned())
        );
        assert_eq!(id(step_room(&rooms, Some("c"), RoomStep::Next)), None);
        assert_eq!(id(step_room(&rooms, Some("a"), RoomStep::Previous)), None);
        assert_eq!(
            id(step_room(&rooms, None, RoomStep::Next)),
            Some("a".to_owned())
        );
        assert_eq!(
            id(step_room(&rooms, None, RoomStep::Previous)),
            Some("c".to_owned())
        );
        assert_eq!(
            id(step_room(&rooms, Some("gone"), RoomStep::Next)),
            Some("a".to_owned())
        );
        assert_eq!(id(step_room::<RoomRow>(&[], None, RoomStep::Next)), None);
    }

    #[test]
    fn the_unread_steps_skip_read_rooms() {
        let rooms = [
            room("a", 2),
            room("b", 0),
            room("c", 0),
            room("d", 1),
            room("e", 0),
        ];
        assert_eq!(
            id(step_room(&rooms, Some("b"), RoomStep::NextUnread)),
            Some("d".to_owned())
        );
        assert_eq!(
            id(step_room(&rooms, Some("c"), RoomStep::PreviousUnread)),
            Some("a".to_owned())
        );
        assert_eq!(id(step_room(&rooms, Some("d"), RoomStep::NextUnread)), None);
        assert_eq!(
            id(step_room(&rooms, Some("a"), RoomStep::PreviousUnread)),
            None
        );
        assert_eq!(
            id(step_room(&rooms, None, RoomStep::NextUnread)),
            Some("a".to_owned())
        );
        assert_eq!(
            id(step_room(&rooms, None, RoomStep::PreviousUnread)),
            Some("d".to_owned())
        );
    }

    #[test]
    fn a_room_with_messages_that_do_not_notify_counts_as_unread_when_stepping() {
        let mut quiet = room("quiet", 0);
        quiet.unread = UnreadBadge::Dot;
        let rooms = [room("a", 0), quiet, room("c", 0)];
        assert_eq!(
            id(step_room(&rooms, Some("a"), RoomStep::NextUnread)),
            Some("quiet".to_owned())
        );
    }
}
