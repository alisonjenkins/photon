//! The room list's filter, and whether the spaces rail is hidden, kept between launches.

use photon_api::navigation::RoomFilter;
use serde::{Deserialize, Serialize};

use crate::Core;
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
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct RoomListChoice {
    filter: SavedFilter,
    spaces_hidden: bool,
}

impl Setting for RoomListChoice {
    const KEY: &'static str = "room_list";
}

/// Keep the filter in `settings`, and the one kept there.
pub fn kept_in(settings: &SettingsService) -> RoomFilter {
    settings.keep::<RoomListChoice>();
    match settings.value::<RoomListChoice>().unwrap_or_default().filter {
        SavedFilter::All => RoomFilter::All,
        SavedFilter::Unread => RoomFilter::Unread,
        SavedFilter::People => RoomFilter::People,
        SavedFilter::Favourites => RoomFilter::Favourites,
        SavedFilter::Mentions => RoomFilter::Mentions,
    }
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
        };
        self.keep_choice(|choice| choice.filter = filter);
    }

    /// Keep whether the rail is `hidden` for the next launch.
    pub(crate) fn keep_rail_hidden(&self, hidden: bool) {
        self.keep_choice(|choice| choice.spaces_hidden = hidden);
    }

    fn keep_choice(&self, change: impl FnOnce(&mut RoomListChoice)) {
        let mut choice = self.settings.value::<RoomListChoice>().unwrap_or_default();
        change(&mut choice);
        if let Err(error) = self.settings.set(&choice) {
            tracing::warn!(%error, "room list choice not kept for the next launch");
        }
    }
}
