//! Where the core lends the call's decoded pictures (contracts/frames.md).
//!
//! The core checks a picture's geometry and lends its planes to [`TileFrames`]. A lent picture
//! lives only for the call, so the sink copies it into the tile's upload there and then; the
//! tile takes the newest upload for its target on the same update.

use photon_api::frames::{FrameSink, FrameTarget, GpuFrame, GpuImport, GpuRefusal, LentPicture};

use super::picture::{self, Upload};

/// The pictures packed for tiles and not yet taken, newest per target.
#[derive(Debug, Default)]
pub struct TileFrames {
    staged: Vec<(FrameTarget, Upload)>,
}

impl TileFrames {
    /// The newest picture packed for `target`, if one is waiting.
    pub fn take(&mut self, target: &FrameTarget) -> Option<Upload> {
        let at = self
            .staged
            .iter()
            .position(|(staged, _)| staged == target)?;
        Some(self.staged.swap_remove(at).1)
    }
}

impl FrameSink for TileFrames {
    type Gpu = ();

    fn show_picture(&mut self, target: &FrameTarget, picture: LentPicture<'_>) {
        let upload = match picture::pack(&picture) {
            Ok(upload) => upload,
            Err(reason) => {
                tracing::warn!(track = ?target.track, %reason, "could not pack a video frame");
                return;
            }
        };
        match self.staged.iter_mut().find(|(staged, _)| staged == target) {
            Some((_, waiting)) => *waiting = upload,
            None => self.staged.push((target.clone(), upload)),
        }
    }

    /// Tiles import no GPU frames yet; the core falls back to lending the decoded picture.
    fn show_gpu_frame(&mut self, _: &FrameTarget, _: GpuFrame<'_>) -> GpuImport {
        GpuImport::Refused(GpuRefusal::NotOnThisPlatform)
    }

    fn clear(&mut self, target: &FrameTarget) {
        self.staged.retain(|(staged, _)| staged != target);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests build small fixed pictures")]
mod tests {
    use elementium_types::{VideoFrame, VideoPicture};
    use photon_api::frames::VideoTrack;
    use photon_api::ids::{DeviceId, UserId};
    use photon_core::call::frames::show;

    use super::*;

    fn target(track: VideoTrack) -> FrameTarget {
        FrameTarget {
            user: UserId::new("@a:example.org"),
            device: DeviceId::new("DEVICE"),
            track,
        }
    }

    fn rgba(fill: u8) -> VideoPicture {
        VideoPicture::Rgba(VideoFrame {
            width: 2,
            height: 2,
            data: vec![fill; 16],
            timestamp_us: 0,
        })
    }

    #[test]
    fn a_tile_takes_the_newest_picture_for_its_target_once() {
        let (camera, screen) = (target(VideoTrack::Camera), target(VideoTrack::Screen));
        let mut frames = TileFrames::default();
        show(&mut frames, &camera, &rgba(1)).unwrap();
        show(&mut frames, &camera, &rgba(2)).unwrap();
        show(&mut frames, &screen, &rgba(3)).unwrap();
        assert_eq!(frames.take(&camera).unwrap().data, vec![2; 16]);
        assert!(frames.take(&camera).is_none(), "a picture is taken once");
        assert_eq!(frames.take(&screen).unwrap().data, vec![3; 16]);
    }

    #[test]
    fn a_cleared_target_has_nothing_waiting() {
        let camera = target(VideoTrack::Camera);
        let mut frames = TileFrames::default();
        show(&mut frames, &camera, &rgba(1)).unwrap();
        frames.clear(&camera);
        assert!(frames.take(&camera).is_none());
    }
}
