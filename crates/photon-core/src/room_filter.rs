//! The room list's filter, kept between launches.

use photon_api::navigation::RoomFilter;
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
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct RoomListChoice {
    filter: SavedFilter,
}

impl Setting for RoomListChoice {
    const KEY: &'static str = "room_list";
}

/// The filter travels to another computer.
#[must_use]
pub const fn moved() -> Moved {
    Moved::whole::<RoomListChoice>()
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
        if let Err(error) = self.settings.set(&RoomListChoice { filter }) {
            tracing::warn!(%error, "room filter not kept for the next launch");
        }
    }
}
