//! Moving around the rooms: the spaces rail, the next and previous room, and the room switcher
//! (spec 017, T015).
//!
//! The core owns which rail entry is shown and works out what each entry holds, so every GUI
//! walks the rail and steps through rooms the same way. Which card is open and which row a GUI
//! highlights stay GUI state.

use std::sync::Arc;

use crate::RoomId;
use crate::observable::Observable;
use crate::strings::MessageId;

/// One entry of the spaces rail, top to bottom: People (direct messages), Home (rooms in no
/// space), then each top-level space. Subspaces are folded into the space above them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RailEntry {
    People,
    #[default]
    Home,
    /// A top-level space.
    Space(RoomId),
}

/// What a rail icon's badge shows for the rooms one entry holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RailUnread {
    /// The notifying messages summed, or the mentions summed when that is more.
    pub count: u32,
    /// The user is mentioned in at least one room.
    pub mentioned: bool,
    /// Something is new in at least one room, notifying or not.
    pub unread: bool,
}

/// One icon on the rail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailItem {
    pub entry: RailEntry,
    /// "People", "Home", or the space's name.
    pub title: Arc<str>,
    /// The space's picture; `None` for People, Home and a space without one.
    pub avatar: Option<Arc<str>>,
    pub unread: RailUnread,
}

/// The rail, and which slice of the room list it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavVm {
    /// Every entry, in the order to draw them.
    pub rail: Arc<[RailItem]>,
    /// The entry whose rooms the list shows: one of `rail` once the core has published it.
    pub shown: RailEntry,
    /// The list's heading for `shown`.
    pub title: Arc<str>,
    /// The rooms the list shows under `shown`, in list order. Spaces are never listed.
    pub visible: Arc<[RoomId]>,
    /// What to say in place of the rows: while the list loads, or when `shown` holds no room.
    /// `None` while there are rows to show. A list failure reads before this.
    pub empty: Option<MessageId>,
}

impl Default for NavVm {
    fn default() -> Self {
        Self {
            rail: Arc::from([]),
            shown: RailEntry::Home,
            title: Arc::from(""),
            visible: Arc::from([]),
            empty: Some(MessageId::LoadingRooms),
        }
    }
}

/// A move to another room from the one that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoomStep {
    Previous,
    Next,
    /// The nearest room above with unread messages.
    PreviousUnread,
    /// The nearest room below with unread messages.
    NextUnread,
}

/// One row of the room switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitcherRow {
    pub room: RoomId,
    /// The room list's label, marked when the call is in the room.
    pub label: Arc<str>,
}

/// What the room switcher lists when asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SwitcherVm {
    /// Every room, in list order.
    pub rows: Vec<SwitcherRow>,
    /// The row to highlight when the switcher opens: the open room, else the call's room, else
    /// the first row.
    pub first: Option<RoomId>,
}

/// What the core offers for moving between rooms.
pub trait NavigationApi: Sized {
    /// The rail and the slice of the list it shows. Kept up to date as the list changes.
    fn navigation(&self) -> &Observable<NavVm>;

    /// Show the rooms of `entry`. Ignored when `entry` is not on the rail.
    fn show_rail_entry(&self, entry: RailEntry);

    /// Show the entry below the shown one (`down`), or above it. Stops at either end.
    fn move_rail(&self, down: bool);

    /// The room `step` leads to from the open room, among the rooms the rail shows, or `None`
    /// when there is none that way. With no room open (or one not shown) Next starts at the
    /// top and Previous at the bottom. The GUI opens it through `RoomsApi::open_room`.
    fn step_room(&self, step: RoomStep) -> Option<RoomId>;

    /// The room switcher's rows as they stand now. Ask again when the room list, the open
    /// room or the call changes.
    fn switcher(&self) -> SwitcherVm;
}
