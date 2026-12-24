//! The room list's filter and order, and whether the spaces rail is hidden, kept between launches.

use photon_api::navigation::{RoomFilter, RoomSort};
use serde::{Deserialize, Serialize};

use crate::Core;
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

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct RoomListChoice {
    filter: SavedFilter,
    sort: SavedSort,
    spaces_hidden: bool,
}

impl Setting for RoomListChoice {
    const KEY: &'static str = "room_list";
}

/// The filter and the order travel to another computer.
#[must_use]
pub const fn moved() -> Moved {
    Moved::whole::<RoomListChoice>()
}

/// Keep the filter and the order in `settings`, and the ones kept there.
pub fn kept_in(settings: &SettingsService) -> (RoomFilter, RoomSort) {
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
    (filter, sort)
}

/// Whether the rail was left hidden; [`kept_in`] has `settings` keep it.
pub fn rail_hidden_in(settings: &SettingsService) -> bool {
    settings
        .value::<RoomListChoice>()
        .is_some_and(|choice| choice.spaces_hidden)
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
