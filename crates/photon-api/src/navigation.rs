//! Moving around the rooms: the spaces rail, the next and previous room, and the room switcher
//! (spec 017, T015).
//!
//! The core owns which rail entry is shown and works out what each entry holds, so every GUI
//! walks the rail and steps through rooms the same way. Which card is open and which row a GUI
//! highlights stay GUI state.

use std::sync::Arc;

use photon_text::tr;

use crate::RoomId;
use crate::UserId;
use crate::observable::Observable;
use crate::people::FoundPerson;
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

/// How the rooms of each [`RoomSection`] are ordered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum RoomSort {
    /// The room with the newest message first.
    #[default]
    Newest,
    /// By name, whatever its case.
    Name,
}

impl RoomSort {
    /// The orders in the order a picker lists them.
    pub const ALL: [Self; 2] = [Self::Newest, Self::Name];

    /// What a picker calls it.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Newest => tr!("Newest"),
            Self::Name => tr!("A to Z"),
        }
    }
}

/// A part of the room list with a heading of its own, in the order they come.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RoomSection {
    /// The rooms the user is asked into.
    Invites,
    Favourites,
    /// The rooms the user put under this heading of their own.
    Own(Arc<str>),
    /// The rooms in none of the others.
    Rooms,
    /// In a space's list, the rooms of this space inside it.
    Space(RoomId),
    LowPriority,
}

/// One section of the list as it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionVm {
    pub section: RoomSection,
    /// What the heading says: the section's name, or its space's.
    pub title: Arc<str>,
    /// The user folded its rooms away.
    pub folded: bool,
    /// The rooms under the heading, in order. Folded, that is only the open room.
    pub rooms: Arc<[RoomId]>,
    /// What is new in the rooms folded away, for the heading to say; nothing while they show.
    pub unread: RailUnread,
}

/// Which rooms the list shows of those its rail entry holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum RoomFilter {
    #[default]
    All,
    /// Rooms with something new, and invites.
    Unread,
    /// Direct chats.
    People,
    Favourites,
    /// Rooms where someone mentioned the user, and invites.
    Mentions,
    /// The rooms the user archived, which no other filter lists.
    Archived,
}

impl RoomFilter {
    /// The filters in the order a picker lists them.
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Unread,
        Self::People,
        Self::Favourites,
        Self::Mentions,
        Self::Archived,
    ];

    /// What a picker calls it.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::All => tr!("All rooms"),
            Self::Unread => tr!("Unread"),
            Self::People => tr!("People"),
            Self::Favourites => tr!("Favourites"),
            Self::Mentions => tr!("Mentions"),
            Self::Archived => tr!("Archived"),
        }
    }
}

/// The rail, and which slice of the room list it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavVm {
    /// Every entry, in the order to draw them.
    pub rail: Arc<[RailItem]>,
    /// The user hid the rail: the GUI leaves it out, `rail` is empty and the list shows every
    /// chat, those in a space and People too.
    pub rail_hidden: bool,
    /// The entry whose rooms the list shows: one of `rail` once the core has published it,
    /// or Home while the rail is hidden.
    pub shown: RailEntry,
    /// The list's heading for `shown`.
    pub title: Arc<str>,
    /// Which of its rooms the list shows.
    pub filter: RoomFilter,
    /// How it orders them.
    pub sort: RoomSort,
    /// The favourites from elsewhere are on Home and in every space's list too.
    pub favourites_everywhere: bool,
    /// The rooms the list shows under `shown` and `filter`, in the order of `sort`. Spaces are never
    /// listed. A filter on Home looks through every chat, those in a space and People too. The
    /// open room stays when reading it takes it out of the filter, until another is opened.
    pub visible: Arc<[RoomId]>,
    /// `visible` by section, folded ones too. Empty when no heading is to show: with a filter
    /// on, or when every room is in the same section.
    pub sections: Arc<[SectionVm]>,
    /// One of `visible` can be marked read:
    /// [`MarkAllReadApi`](crate::mark_all_read::MarkAllReadApi) marks them all.
    pub unread: bool,
    /// What to say in place of the rows: while the list loads, or when `shown` holds no room.
    /// `None` while there are rows to show. A list failure reads before this.
    pub empty: Option<MessageId>,
}

impl Default for NavVm {
    fn default() -> Self {
        Self {
            rail: Arc::from([]),
            rail_hidden: false,
            shown: RailEntry::Home,
            title: Arc::from(""),
            filter: RoomFilter::All,
            sort: RoomSort::Newest,
            favourites_everywhere: false,
            visible: Arc::from([]),
            sections: Arc::from([]),
            unread: false,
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
    /// The next room with a mention, unread direct chat or invite, in any space, starting again
    /// from the top after the last.
    NextMention,
}

/// A move through the rooms opened since sign-in, as a browser moves through pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Visit {
    /// To the room that was open before.
    Back,
    /// To the room [`Self::Back`] came from.
    Forward,
}

/// One row of the room switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitcherRow {
    pub room: RoomId,
    /// The room list's label, marked when the call is in the room.
    pub label: Arc<str>,
    /// The room's picture's `mxc://` URI, if it has one.
    pub avatar: Option<Arc<str>>,
    /// The name of the space the room is in, to tell rooms of the same name apart.
    pub space: Option<Arc<str>>,
}

/// What the room switcher lists when asked for what was typed in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SwitcherVm {
    /// The rooms and direct chats that match what was typed, best first; every one while
    /// nothing is typed. Among equal matches come the ones with a mention, then the unread ones,
    /// the one looked at before, and the ones opened most; the open room goes last.
    pub rows: Vec<SwitcherRow>,
    /// The row to highlight: the first. With no room open and nothing typed that is the call's
    /// room, if there is a call.
    pub first: Option<RoomId>,
    /// The people [`PeopleApi`](crate::people::PeopleApi) found for the same text, listed after
    /// the rooms. Someone whose chat is plainly in `rows` already is left out.
    pub people: Vec<FoundPerson>,
    /// The person to highlight when no room matches: the whole user id typed, or the only
    /// person found. Picking someone new invites them, so nobody is suggested by a guess.
    pub first_person: Option<UserId>,
    /// What was typed is a room's address or a link to a room: offer to look it up with
    /// [`JoinApi::look_up_room`](crate::join::JoinApi::look_up_room), after the people.
    pub address: bool,
    /// A line about the search for people, when the list does not speak for itself.
    pub note: Option<&'static str>,
}

/// What the core offers for moving between rooms.
pub trait NavigationApi: Sized {
    /// The rail and the slice of the list it shows. Kept up to date as the list changes.
    fn navigation(&self) -> &Observable<NavVm>;

    /// Show the rooms of `entry`. Ignored when `entry` is not on the rail.
    fn show_rail_entry(&self, entry: RailEntry);

    /// Show only the rooms `filter` lets through, under whichever entry is shown. Kept between
    /// launches.
    fn filter_rooms(&self, filter: RoomFilter);

    /// Order the list by `sort`. Kept between launches.
    fn sort_rooms(&self, sort: RoomSort);

    /// Whether every favourite is on Home and in each space's list, wherever it belongs, so
    /// they stay in reach. A list with a filter on keeps to its own rooms. Kept between
    /// launches.
    fn show_favourites_everywhere(&self, everywhere: bool);

    /// Fold the rooms of `section` away under its heading, or show them again. Kept between
    /// launches.
    fn fold_section(&self, section: RoomSection, folded: bool);

    /// Hide the rail, or show it again on Home. Kept between launches.
    fn hide_rail(&self, hidden: bool);

    /// Show the entry below the shown one (`down`), or above it. Stops at either end.
    fn move_rail(&self, down: bool);

    /// The top-level spaces that hold `room`, itself or through a subspace, in the rail's order.
    /// Show one with [`Self::show_rail_entry`]. Empty when it is in none, or is not in the list.
    fn spaces_of(&self, room: &RoomId) -> Vec<RailItem>;

    /// The room `step` leads to from the open room, among the rooms the rail shows, or `None`
    /// when there is none that way. With no room open (or one not shown) Next starts at the
    /// top and Previous at the bottom. [`RoomStep::NextMention`] looks through every chat. The GUI opens it through `RoomsApi::open_room`.
    fn step_room(&self, step: RoomStep) -> Option<RoomId>;

    /// Go `visit` through the rooms opened since sign-in and say which room that is, or `None`
    /// when there is none that way. Rooms no longer in the list are passed over. The GUI opens
    /// it through `RoomsApi::open_room`, which keeps its place among them; opening any other
    /// room forgets those that were ahead.
    fn visit_room(&self, visit: Visit) -> Option<RoomId>;

    /// The room switcher's rows as they stand now for `query`, the text typed in it. Each word
    /// typed must be in the room's name or its space's; case does not matter. A direct chat
    /// goes by the other person's name. It lists the people a
    /// [`find_people`](crate::people::PeopleApi::find_people) for the same text found, but does
    /// not search for them itself. Ask again when the text, the room list, the people found, the
    /// open room or the call changes.
    fn switcher(&self, query: &str) -> SwitcherVm;
}
