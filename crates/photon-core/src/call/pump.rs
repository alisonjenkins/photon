//! Each video track's newest frame, handed to a frontend's [`FrameSink`].
//!
//! A decoder puts frames in its track's [`FrameSlot`], which asks the UI for a frame. The
//! frontend then calls the pump, which takes whatever each slot holds and lends it to the
//! sink; nothing runs on a timer. The pump also follows the call's tiles: a track that left
//! has its tile cleared, and a track that came back on a new slot is read from that one.
//!
//! [`FrameSlot`]: elementium_platform::FrameSlot

use elementium_platform::SlotFrame;
use photon_api::frames::FrameSink;

use super::frames::show_frame;
use super::tiles::TileTrack;

/// The tracks a frontend is shown, and the tiles revision they came from.
#[derive(Debug, Default)]
pub struct FramePump {
    /// The [`CallDetail`](super::status::CallDetail) revision `tracks` was read at; `None`
    /// before the first read.
    revision: Option<u64>,
    tracks: Vec<TileTrack>,
}

impl FramePump {
    /// The tiles revision the pump follows, so a caller reads the tiles again only when it
    /// moved.
    #[must_use]
    pub const fn revision(&self) -> Option<u64> {
        self.revision
    }

    /// Follow `tracks`, read at `revision`. A track that left has its waiting frame dropped
    /// and its tile cleared, unless a track still here shows on the same tile.
    pub fn follow(&mut self, revision: u64, tracks: Vec<TileTrack>, sink: &mut impl FrameSink) {
        for gone in &self.tracks {
            if tracks.iter().any(|t| t.track_id == gone.track_id) {
                continue;
            }
            // A frame left waiting would flash on the tile if the track came back.
            drop(gone.slot.take());
            if !tracks.iter().any(|t| t.target == gone.target) {
                sink.clear(&gone.target);
            }
            tracing::debug!(track_id = ?gone.track_id, "frame pump dropped a track");
        }
        self.revision = Some(revision);
        self.tracks = tracks;
    }

    /// Lend each track's newest waiting frame to `sink`. A frame the core rejects is dropped
    /// and logged; the tile keeps its last picture. A GPU frame the sink refuses turns its
    /// track to pictures, through the slot.
    pub fn show(&self, sink: &mut impl FrameSink) {
        for track in &self.tracks {
            let Some(frame) = track.slot.take() else {
                continue;
            };
            let on_gpu = matches!(frame, SlotFrame::Gpu(_));
            if let Err(reason) = show_frame(sink, &track.target, &track.slot, frame) {
                tracing::warn!(track_id = ?track.track_id, on_gpu, %reason, "dropped a video frame");
            }
        }
    }
}
