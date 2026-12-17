//! The spaces rail's selection. The rail itself (entries, rows, badge, heading, movement) is
//! `photon_core::rail`, re-exported here.

use bevy::prelude::*;

pub use photon_core::rail::{
    RailEntry, RailUnread, rail_entries, rail_moved, rail_title, rail_unread, visible_rooms,
};

/// The rail entry whose rooms the list shows.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct RailSelection {
    pub entry: RailEntry,
}
