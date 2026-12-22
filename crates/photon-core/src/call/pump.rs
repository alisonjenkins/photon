//! Each video track's newest frame, handed to a frontend's [`FrameSink`].
//!
//! A decoder puts frames in its track's [`FrameSlot`], which asks the UI for a frame. The
//! frontend then calls the pump, which takes whatever each slot holds and lends it to the
//! sink; nothing runs on a timer. The pump also follows the call's tiles: a track that left
//! has its tile cleared, and a track that came back on a new slot is read from that one.
//!
//! [`FrameSlot`]: photon_platform::FrameSlot

use photon_platform::SlotFrame;
use photon_platform::call_media::TrackKind;
use photon_api::frames::{FrameSink, FrameTarget};

use super::frames::show_frame;
use super::tiles::TileTrack;

/// The tracks a frontend is shown, and the tiles revision they came from.
#[derive(Debug, Default)]
pub struct FramePump {
    /// The [`CallDetail`](super::status::CallDetail) revision `tracks` was read at; `None`
    /// before the first read.
    revision: Option<u64>,
    tracks: Vec<TileTrack>,
    /// The tiles nobody can see, as the frontend last said.
    hidden: Vec<FrameTarget>,
}

impl FramePump {
    /// The tiles revision the pump follows, so a caller reads the tiles again only when it
    /// moved.
    #[must_use]
    pub const fn revision(&self) -> Option<u64> {
        self.revision
    }

    /// Follow `tracks`, read at `revision`. A track that left has its waiting frame dropped
    /// and its tile cleared, unless a track still here shows on the same tile. The cameras
    /// among them share the UI's frames from here on.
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
        for camera in tracks.iter().filter(|t| t.kind == TrackKind::Camera) {
            camera.slot.share_frames();
        }
        self.revision = Some(revision);
        self.tracks = tracks;
        self.tell_slots();
    }

    /// The tiles in `hidden` cannot be seen, and all others can. Their slots say so to a
    /// decoder that only feeds a tile, such as the own camera's preview, which then rests.
    pub fn set_hidden(&mut self, hidden: Vec<FrameTarget>) {
        self.hidden = hidden;
        self.tell_slots();
    }

    /// Whether `target` shows this device's own video rather than someone else's.
    #[must_use]
    pub fn is_own(&self, target: &FrameTarget) -> bool {
        self.tracks
            .iter()
            .any(|track| track.participant.is_none() && &track.target == target)
    }

    fn tell_slots(&self) {
        for track in &self.tracks {
            track
                .slot
                .set_watched(!self.hidden.contains(&track.target));
        }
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

#[cfg(test)]
mod tests {
    use photon_api::frames::{FrameTarget, GpuFrame, GpuImport, GpuRefusal, LentPicture};
    use photon_platform::FrameSlot;
    use photon_platform::call_media::{ParticipantId, TrackId, TrackKind};

    use super::*;
    use crate::call::frames::target;
    use photon_api::frames::VideoTrack;

    struct Nowhere;

    impl FrameSink for Nowhere {
        type Gpu = ();

        fn show_picture(&mut self, _: &FrameTarget, _: LentPicture<'_>) {}

        fn show_gpu_frame(&mut self, _: &FrameTarget, _: GpuFrame) -> GpuImport {
            GpuImport::Refused(GpuRefusal::NotOnThisPlatform)
        }

        fn clear(&mut self, _: &FrameTarget) {}
    }

    fn track(kind: TrackKind, shown_as: VideoTrack) -> TileTrack {
        let who = ParticipantId {
            user_id: "@a:example.org".to_owned(),
            device_id: "DEVICE".to_owned(),
        };
        TileTrack {
            track_id: TrackId(format!("{kind:?}")),
            kind,
            target: target(&who, shown_as),
            participant: Some(who),
            slot: FrameSlot::default(),
        }
    }

    /// A shared screen may send one picture and then nothing, so it keeps asking for a frame
    /// of its own.
    #[test]
    fn cameras_share_frames_and_screens_do_not() {
        let camera = track(TrackKind::Camera, VideoTrack::Camera);
        let screen = track(TrackKind::Screen, VideoTrack::Screen);
        FramePump::default().follow(1, vec![camera.clone(), screen.clone()], &mut Nowhere);
        assert!(camera.slot.shares_frames());
        assert!(!screen.slot.shares_frames());
    }

    #[test]
    fn a_hidden_tiles_slot_is_not_watched_even_when_its_track_comes_back() {
        let camera = track(TrackKind::Camera, VideoTrack::Camera);
        let mut pump = FramePump::default();
        pump.follow(1, vec![camera.clone()], &mut Nowhere);
        pump.set_hidden(vec![camera.target.clone()]);
        assert!(!camera.slot.is_watched());

        let again = track(TrackKind::Camera, VideoTrack::Camera);
        pump.follow(2, vec![again.clone()], &mut Nowhere);
        assert!(!again.slot.is_watched());

        pump.set_hidden(Vec::new());
        assert!(again.slot.is_watched());
    }
}
