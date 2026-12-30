//! What the user does to a room from the list: favourite or low priority, muting it, and
//! marking it read or unread (spec 015 US8 and US16, parity rows R5 and R7).
//!
//! [`RoomMenuApi::open_room_menu`] opens one room's menu; every other call acts on the room it
//! is open for. A request that goes through closes the menu, and one that fails says so on it.
//! [`RoomMenuApi::mark_notified_read`] is apart: a notification has no menu, nor has a key.

use std::sync::Arc;

use crate::RoomId;
use crate::observable::Observable;
use crate::rooms::RoomsFailure;
use crate::session::{BoxFuture, Session, SignedIn};

/// Where the user keeps a room in the list. Their other clients share it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum RoomTag {
    /// Among the rest, by when something was last said.
    #[default]
    None,
    /// Above the other rooms.
    Favourite,
    /// Below the other rooms.
    LowPriority,
}

/// Where the user put a room by hand among the others under its heading: lower comes first.
///
/// Matrix keeps it as the `order` of the room's tag, a number from 0 to 1. The user's other
/// clients share it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
// The bits of a number from 0 to 1: in that range they compare as the number does.
pub struct Place(u64);

impl Place {
    /// The place Matrix has as `order`. One outside 0 to 1, which another client should not
    /// have set, is taken for the nearest end.
    #[must_use]
    pub fn new(order: f64) -> Self {
        let order = order.clamp(0.0, 1.0);
        // Also for what is not a number, and for a negative zero, whose bits compare above
        // every other place.
        Self(if order > 0.0 { order.to_bits() } else { 0 })
    }

    /// The place as Matrix has it.
    #[must_use]
    pub const fn order(self) -> f64 {
        f64::from_bits(self.0)
    }
}

/// One step for a room among those listed with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoomMove {
    Up,
    Down,
}

/// Where something dragged is dropped, on what is under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropAt {
    Above,
    /// In it: only a folder of spaces holds anything.
    Into,
    Below,
}

/// The most characters in a heading of the user's own. Matrix takes 255 bytes for the tag that
/// keeps it, and a character is at most four.
pub const OWN_SECTION_MAX_CHARS: usize = 60;

/// How long notifications are held back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Snooze {
    Hour,
    EightHours,
    /// Until 08:00 the next day.
    Tomorrow,
}

/// The open room menu.
#[derive(Debug, Clone, PartialEq, Eq)]
// Separate facts about one room, any of which can hold with any other.
#[allow(clippy::struct_excessive_bools)]
pub struct RoomMenuVm {
    pub room: RoomId,
    /// Where the room is kept now.
    pub tag: RoomTag,
    /// The room is archived: offer to bring it back.
    pub archived: bool,
    /// The heading of the user's own that the room is under.
    pub own_section: Option<Arc<str>>,
    /// Every heading of the user's own, by name.
    pub own_sections: Arc<[Arc<str>]>,
    /// The room can go one up among the rooms listed under its heading. Only favourites and
    /// rooms under a heading of the user's own are put in order by hand.
    pub may_move_up: bool,
    /// The room can go one down there.
    pub may_move_down: bool,
    /// The account may invite people to the room. `false` until
    /// [`RoomMenuApi::read_room_menu`] has looked.
    pub may_invite: bool,
    /// Something in the room is unread, or the user marked it so: offer to mark it read, and
    /// otherwise unread.
    pub unread: bool,
    /// Nothing in the room notifies: offer to unmute it, and otherwise to mute it. `false`
    /// until [`RoomMenuApi::read_room_menu`] has looked.
    pub muted: bool,
    /// When this device notifies about the room's messages again, such as `14:32`; `None`
    /// unless it is snoozed.
    pub snoozed: Option<String>,
    /// The homeserver is being asked.
    pub busy: bool,
    /// Why the last request did not go through.
    pub failure: Option<RoomsFailure>,
}

/// What the core offers for a room in the list.
pub trait RoomMenuApi: Sized {
    /// The open menu; `None` while none is open.
    fn room_menu(&self) -> &Observable<Option<RoomMenuVm>>;

    /// Open the menu of `room`, replacing another. Does nothing for a room the user is not in:
    /// an invite is answered on its card.
    fn open_room_menu(&self, room: &RoomId);

    /// Look up what the list does not say about the menu's room: whether it is muted, and
    /// whether the account may invite to it. `None` when no menu is open.
    fn read_room_menu(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Close the menu. A request still running goes on.
    fn close_room_menu(&self);

    /// Keep the menu's room under `tag`. `None` when no menu is open or a request is running.
    fn tag_room(&self, session: &Session<SignedIn>, tag: RoomTag) -> Option<BoxFuture<()>>;

    /// Archive the menu's room, or bring it back. An archived room is in no list but the
    /// [`Archived`](crate::navigation::RoomFilter::Archived) one until something new is said
    /// in it. `None` as for [`Self::tag_room`].
    fn archive_room(&self, session: &Session<SignedIn>, archived: bool) -> Option<BoxFuture<()>>;

    /// Put the menu's room under the heading `section`, a new one or one of
    /// [`RoomMenuVm::own_sections`], or under none. A heading lasts while a room is under it.
    /// `None` as for [`Self::tag_room`], and for a name that is blank or longer than
    /// [`OWN_SECTION_MAX_CHARS`].
    fn set_own_section(
        &self,
        session: &Session<SignedIn>,
        section: Option<&str>,
    ) -> Option<BoxFuture<()>>;

    /// Move the menu's room one up or down among the rooms listed under its heading. A room put
    /// in order by hand comes above those that are not, and stays there however the rest are
    /// sorted. `None` as for [`Self::tag_room`], and when it cannot go that way.
    fn move_room(&self, session: &Session<SignedIn>, step: RoomMove) -> Option<BoxFuture<()>>;

    /// Move `room` next to `onto`, which is listed under the same heading of those that are put
    /// in order by hand, with no menu open. `None` when they are not under one such heading,
    /// when that is where it is, and while another drag is with the homeserver. The GUI must run
    /// the future.
    fn drop_room(
        &self,
        session: &Session<SignedIn>,
        room: &RoomId,
        onto: &RoomId,
        at: DropAt,
    ) -> Option<BoxFuture<Result<(), RoomsFailure>>>;

    /// Mute the menu's room, or let it notify as the account's default again. `None` as for
    /// [`Self::tag_room`].
    fn mute_room(&self, session: &Session<SignedIn>, muted: bool) -> Option<BoxFuture<()>>;

    /// Hold back this device's notifications about the messages of the menu's room, or for
    /// `None` no longer, and close the menu. Its calls still ring. Does nothing when no menu is
    /// open or a request is running.
    fn snooze_room(&self, snooze: Option<Snooze>);

    /// Mark `room` read to its end from a notification about it, or with a key, with no menu
    /// open. One that fails leaves the room unread in the list. `None` when the user is not in the room.
    fn mark_notified_read(
        &self,
        session: &Session<SignedIn>,
        room: &RoomId,
    ) -> Option<BoxFuture<()>>;

    /// Mark the menu's room read to its end, without opening it. `None` as for
    /// [`Self::tag_room`].
    fn mark_room_read(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Mark the menu's room unread, as a reminder. It reads as unread until it is next marked
    /// read or something new in it is read. `None` as for [`Self::tag_room`].
    fn mark_room_unread(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;
}

#[cfg(test)]
mod tests {
    use super::Place;

    #[test]
    fn places_compare_as_their_orders_do() {
        let places = [-1.0, 0.25, 0.5, 0.75, 1.0].map(Place::new);
        assert!(places.is_sorted());
        assert_eq!(Place::new(-0.0), Place::new(0.0));
        assert_eq!(Place::new(f64::NAN), Place::new(0.0));
        assert_eq!(Place::new(7.0), Place::new(1.0));
        assert_eq!(Place::new(0.25).order().to_bits(), 0.25_f64.to_bits());
    }
}
