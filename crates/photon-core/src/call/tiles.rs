//! A video track that should have a tile.

use elementium_platform::call_media::{FrameSlot, ParticipantId, TrackId, TrackKind};

/// A video track that should have a tile.
#[derive(Debug, Clone)]
pub struct TileTrack {
    pub track_id: TrackId,
    pub kind: TrackKind,
    /// `None` for the local preview.
    pub participant: Option<ParticipantId>,
    pub slot: FrameSlot,
}
