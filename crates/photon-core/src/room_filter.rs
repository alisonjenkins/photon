//! The room list's filter, order and folded sections, and whether the spaces rail is hidden, kept
//! between launches.

use std::collections::BTreeSet;

use photon_api::RoomId;
use photon_api::navigation::{RoomFilter, RoomSection, RoomSort};
use serde::{Deserialize, Serialize};

use crate::Core;
use crate::rooms::Arrangement;
use crate::settings::transfer::Moved;
use crate::settings::{Setting, SettingsService};

/// [`RoomFilter`] as its file names it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SavedFilter {
    #[default]
    All,
    Unread,
    People,
    Favourites,
    Mentions,
    Archived,
}

/// [`RoomSort`] as its file names it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SavedSort {
    #[default]
    Newest,
    Name,
}

/// [`RoomSection`] as its file names it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedSection {
    Invites,
    Favourites,
    /// The rooms under this heading of the user's own.
    Own(String),
    Rooms,
    /// The rooms of the space with this id.
    Space(String),
    LowPriority,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct RoomListChoice {
    filter: SavedFilter,
    sort: SavedSort,
    folded: BTreeSet<SavedSection>,
    spaces_hidden: bool,
    favourites_everywhere: bool,
}

impl Setting for RoomListChoice {
    const KEY: &'static str = "room_list";
}

/// How the list shows travels to another computer.
#[must_use]
pub const fn moved() -> Moved {
    Moved::whole::<RoomListChoice>()
}

/// Keep how the list shows in `settings`, and how it was kept there.
pub fn kept_in(settings: &SettingsService) -> Arrangement {
    settings.keep::<RoomListChoice>();
    let kept = settings.value::<RoomListChoice>().unwrap_or_default();
    let filter = match kept.filter {
        SavedFilter::All => RoomFilter::All,
        SavedFilter::Unread => RoomFilter::Unread,
        SavedFilter::People => RoomFilter::People,
        SavedFilter::Favourites => RoomFilter::Favourites,
        SavedFilter::Mentions => RoomFilter::Mentions,
        SavedFilter::Archived => RoomFilter::Archived,
    };
    let sort = match kept.sort {
        SavedSort::Newest => RoomSort::Newest,
        SavedSort::Name => RoomSort::Name,
    };
    let section = |saved| match saved {
        SavedSection::Invites => RoomSection::Invites,
        SavedSection::Favourites => RoomSection::Favourites,
        SavedSection::Own(name) => RoomSection::Own(name.into()),
        SavedSection::Rooms => RoomSection::Rooms,
        SavedSection::Space(id) => RoomSection::Space(RoomId::new(id)),
        SavedSection::LowPriority => RoomSection::LowPriority,
    };
    Arrangement {
        filter,
        sort,
        favourites_everywhere: kept.favourites_everywhere,
        folded: kept.folded.into_iter().map(section).collect(),
        rail_hidden: kept.spaces_hidden,
    }
}

impl<P> Core<P> {
    /// Keep `filter` for the next launch.
    pub(crate) fn keep_filter(&self, filter: RoomFilter) {
        let filter = match filter {
            RoomFilter::All => SavedFilter::All,
            RoomFilter::Unread => SavedFilter::Unread,
            RoomFilter::People => SavedFilter::People,
            RoomFilter::Favourites => SavedFilter::Favourites,
            RoomFilter::Mentions => SavedFilter::Mentions,
            RoomFilter::Archived => SavedFilter::Archived,
        };
        self.keep_choice(|kept| kept.filter = filter);
    }

    /// Keep `sort` for the next launch.
    pub(crate) fn keep_sort(&self, sort: RoomSort) {
        let sort = match sort {
            RoomSort::Newest => SavedSort::Newest,
            RoomSort::Name => SavedSort::Name,
        };
        self.keep_choice(|kept| kept.sort = sort);
    }

    /// Keep whether favourites show in every list for the next launch.
    pub(crate) fn keep_favourites_everywhere(&self, everywhere: bool) {
        self.keep_choice(|kept| kept.favourites_everywhere = everywhere);
    }

    /// Keep which sections are `folded` for the next launch.
    pub(crate) fn keep_folded(&self, folded: &BTreeSet<RoomSection>) {
        let section = |section: &RoomSection| match section {
            RoomSection::Invites => SavedSection::Invites,
            RoomSection::Favourites => SavedSection::Favourites,
            RoomSection::Own(name) => SavedSection::Own(name.to_string()),
            RoomSection::Rooms => SavedSection::Rooms,
            RoomSection::Space(id) => SavedSection::Space(id.to_string()),
            RoomSection::LowPriority => SavedSection::LowPriority,
        };
        self.keep_choice(|kept| kept.folded = folded.iter().map(section).collect());
    }

    /// Keep whether the rail is `hidden` for the next launch.
    pub(crate) fn keep_rail_hidden(&self, hidden: bool) {
        self.keep_choice(|kept| kept.spaces_hidden = hidden);
    }

    fn keep_choice(&self, change: impl FnOnce(&mut RoomListChoice)) {
        let mut kept = self.settings.value::<RoomListChoice>().unwrap_or_default();
        change(&mut kept);
        if let Err(error) = self.settings.set(&kept) {
            tracing::warn!(%error, "the room list's choices are not kept for the next launch");
        }
    }
}
