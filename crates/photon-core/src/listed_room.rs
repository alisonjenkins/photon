//! A room of the port's list, with the row the list shows for it.
//!
//! A sync changes one room and leaves hundreds alone. Each room keeps the row made of it until
//! it changes, so showing the list again makes one new row and not all of them, and the rows
//! that stay share their strings with the ones the GUI holds.

use std::cell::OnceCell;
use std::ops::Deref;
use std::ops::DerefMut;

use photon_api::rooms::RoomRow;
use photon_client::RoomSummary;

use crate::rooms::row_of;

/// A [`RoomSummary`] and its row. Reaching for the summary to change it drops the row, so the
/// two never disagree.
#[derive(Debug)]
pub struct ListedRoom {
    summary: RoomSummary,
    row: OnceCell<RoomRow>,
}

impl ListedRoom {
    pub const fn new(summary: RoomSummary) -> Self {
        Self {
            summary,
            row: OnceCell::new(),
        }
    }

    /// The row as the summary alone makes it, made when first asked for.
    pub fn row(&self) -> &RoomRow {
        self.row.get_or_init(|| row_of(&self.summary))
    }
}

impl Deref for ListedRoom {
    type Target = RoomSummary;

    fn deref(&self) -> &RoomSummary {
        &self.summary
    }
}

impl DerefMut for ListedRoom {
    fn deref_mut(&mut self) -> &mut RoomSummary {
        self.row.take();
        &mut self.summary
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photon_client::{CallIntent, Membership, RoomKind, UnreadCounts};

    use super::*;

    fn room() -> ListedRoom {
        ListedRoom::new(RoomSummary {
            room_id: "!a:example.org".to_owned(),
            display_name: "General".to_owned(),
            encrypted: false,
            unread: UnreadCounts::default(),
            membership: Membership::Joined,
            kind: RoomKind::Room,
            avatar: None,
            call: Vec::new(),
            call_intent: CallIntent::Unspecified,
            powers: photon_client::RoomPowers::default(),
            topic: None,
            public: false,
            marks: photon_client::RoomMarks::default(),
            versions: photon_client::RoomVersions::default(),
        })
    }

    #[test]
    fn an_unchanged_room_keeps_its_row() {
        let room = room();
        let first = Arc::clone(&room.row().name);
        assert!(Arc::ptr_eq(&first, &room.row().name));
    }

    #[test]
    fn a_changed_room_gets_a_new_row() {
        let mut room = room();
        assert_eq!(&*room.row().name, "General");
        room.display_name = "Standup".to_owned();
        assert_eq!(&*room.row().name, "Standup");
    }
}
