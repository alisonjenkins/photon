//! Where the core lends the call's decoded pictures (contracts/frames.md).
//!
//! The core checks a picture's geometry and lends its planes to [`TileFrames`]. A lent picture
//! lives only for the call, so the sink copies it into the tile's upload there and then; the
//! tile takes the newest upload for its target on the same update.
//!
//! A GPU frame (a DMA-BUF the decoder lends) is converted on the GUI's own device once
//! [`TileFrames::connect_gpu`] has it, and staged as a [`GpuPicture`]. Until then the sink
//! refuses GPU frames as not ready, and the core offers the track's next frame again. On a GPU
//! other than the decoder's the refusal is for good, and the core sends the track pictures.

use photon_api::frames::{CpuPicture, FrameSink, FrameTarget, GpuFrame, GpuImport, GpuRefusal};

use super::picture::{self, Upload};
#[cfg(target_os = "linux")]
pub use photon_gpu_import::GpuPicture;

/// No GPU pictures off Linux; nothing can build one.
#[cfg(not(target_os = "linux"))]
#[derive(Debug, Clone)]
pub struct GpuPicture(std::convert::Infallible);

/// What a tile takes: a packed picture to upload, or a converted GPU texture to copy.
#[derive(Debug)]
pub enum Staged {
    Pixels(Upload),
    Gpu(GpuPicture),
}

/// Whether GPU frames can be converted here.
#[derive(Debug, Default)]
enum Gpu {
    /// The renderer has not handed over its device yet, or there is none (headless).
    #[default]
    Unconnected,
    /// The device cannot take the decoder's buffers.
    #[cfg(target_os = "linux")]
    Refuse(GpuRefusal),
    #[cfg(target_os = "linux")]
    Ready(photon_gpu_import::GpuTiles),
}

/// The pictures staged for tiles and not yet taken, newest per target.
#[derive(Debug, Default)]
pub struct TileFrames {
    staged: Vec<(FrameTarget, Staged)>,
    gpu: Gpu,
}

impl TileFrames {
    /// The newest picture staged for `target`, if one is waiting.
    pub fn take(&mut self, target: &FrameTarget) -> Option<Staged> {
        let at = self
            .staged
            .iter()
            .position(|(staged, _)| staged == target)?;
        Some(self.staged.swap_remove(at).1)
    }

    /// Whether the GPU path has been decided, either way.
    #[must_use]
    pub const fn gpu_connected(&self) -> bool {
        !matches!(self.gpu, Gpu::Unconnected)
    }

    /// Convert GPU frames on the renderer's `device`, if it is the decoder's GPU and can
    /// import DMA-BUFs; refuse them otherwise. `adapter` is the renderer's adapter.
    #[cfg(target_os = "linux")]
    pub fn connect_gpu(
        &mut self,
        device: wgpu::Device,
        queue: wgpu::Queue,
        adapter: &wgpu::AdapterInfo,
        decoder: Option<photon_gpu_import::PciIds>,
    ) {
        let renderer = photon_gpu_import::PciIds {
            vendor: adapter.vendor,
            device: adapter.device,
        };
        let refusal = photon_gpu_import::gpu_refusal(
            renderer,
            decoder,
            device
                .features()
                .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF),
        );
        tracing::info!(
            adapter = %adapter.name,
            backend = ?adapter.backend,
            ?renderer,
            ?decoder,
            ?refusal,
            "call video GPU import decided"
        );
        self.gpu = refusal.map_or_else(
            || Gpu::Ready(photon_gpu_import::GpuTiles::new(device, queue)),
            Gpu::Refuse,
        );
    }

    fn stage(&mut self, target: &FrameTarget, staged: Staged) {
        match self.staged.iter_mut().find(|(kept, _)| kept == target) {
            Some((_, waiting)) => *waiting = staged,
            None => self.staged.push((target.clone(), staged)),
        }
    }
}

impl FrameSink for TileFrames {
    type Gpu = ();

    fn show_picture(&mut self, target: &FrameTarget, picture: CpuPicture) {
        let upload = match picture::pack(&picture) {
            Ok(upload) => upload,
            Err(reason) => {
                tracing::warn!(track = ?target.track, %reason, "could not pack a video frame");
                return;
            }
        };
        self.stage(target, Staged::Pixels(upload));
    }

    /// Convert the frame and drop it, which hands the decoder its surface back. Before the
    /// renderer's device arrives the frame is refused as not ready; any other refusal is for
    /// good, and the core sends the track pictures from then on.
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    fn show_gpu_frame(&mut self, target: &FrameTarget, frame: GpuFrame) -> GpuImport {
        match &mut self.gpu {
            #[cfg(target_os = "linux")]
            Gpu::Unconnected => GpuImport::Refused(GpuRefusal::NotReady),
            #[cfg(not(target_os = "linux"))]
            Gpu::Unconnected => GpuImport::Refused(GpuRefusal::NotOnThisPlatform),
            #[cfg(target_os = "linux")]
            Gpu::Refuse(reason) => GpuImport::Refused(*reason),
            #[cfg(target_os = "linux")]
            Gpu::Ready(tiles) => match tiles.show(target, &frame) {
                Ok(picture) => {
                    drop(frame);
                    self.stage(target, Staged::Gpu(picture));
                    GpuImport::Imported
                }
                Err(error) => {
                    tracing::warn!(
                        track = ?target.track,
                        error = %error,
                        source = ?std::error::Error::source(&error),
                        "refused a GPU video frame"
                    );
                    GpuImport::Refused(error.refusal())
                }
            },
        }
    }

    fn clear(&mut self, target: &FrameTarget) {
        self.staged.retain(|(staged, _)| staged != target);
        #[cfg(target_os = "linux")]
        if let Gpu::Ready(tiles) = &mut self.gpu {
            tiles.clear(target);
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests build small fixed pictures"
)]
mod tests {
    #[cfg(unix)]
    use photon_platform::call_media::{FrameSlot, SlotFrame};
    #[cfg(unix)]
    use photon_types::dmabuf::{
        DmaBufLayout, DmaBufLease, DmaBufPlane, LeaseKey, LeaseReturns,
    };
    use photon_types::{VideoFrame, VideoPicture};
    use photon_api::frames::VideoTrack;
    use photon_api::ids::{DeviceId, UserId};
    use photon_core::call::frames::show;
    #[cfg(unix)]
    use photon_core::call::frames::{Rejected, show_frame};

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

    fn pixels(staged: Option<Staged>) -> Vec<u8> {
        match staged {
            Some(Staged::Pixels(upload)) => upload.data,
            other => panic!("expected a packed picture, got {other:?}"),
        }
    }

    /// A lease on `/dev/null`: enough for a sink that refuses before touching the buffer.
    #[cfg(unix)]
    fn lease(returns: &LeaseReturns) -> DmaBufLease {
        let fd = std::fs::File::open("/dev/null").unwrap();
        returns
            .lend(
                LeaseKey {
                    generation: 1,
                    surface: 3,
                },
                DmaBufLayout {
                    fourcc: 0x3231_564e,
                    modifier: 0,
                    width: 64,
                    height: 64,
                },
                vec![fd.into()],
                &[
                    DmaBufPlane {
                        object: 0,
                        offset: 0,
                        pitch: 64,
                    },
                    DmaBufPlane {
                        object: 0,
                        offset: 4096,
                        pitch: 64,
                    },
                ],
            )
            .unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn before_the_renderers_device_arrives_gpu_frames_are_handed_back_and_the_track_kept() {
        let camera = target(VideoTrack::Camera);
        let mut frames = TileFrames::default();
        let returns = LeaseReturns::default();
        let slot = FrameSlot::default();
        let shown = show_frame(&mut frames, &camera, &slot, SlotFrame::Gpu(lease(&returns)));
        let linux = cfg!(target_os = "linux");
        let reason = if linux {
            GpuRefusal::NotReady
        } else {
            GpuRefusal::NotOnThisPlatform
        };
        assert_eq!(shown, Err(Rejected::GpuRefused(reason)));
        assert_eq!(returns.returned().count(), 1, "the surface goes back");
        assert_eq!(
            slot.takes_gpu_frames(),
            linux,
            "Linux offers the next frame to the GPU"
        );
        assert!(frames.take(&camera).is_none());
        assert!(!frames.gpu_connected());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn converted_pictures_have_the_format_of_the_tile_image_they_are_copied_into() {
        // A texture copy needs both formats equal; a mismatch would drop every copy.
        assert_eq!(photon_gpu_import::TARGET_FORMAT, picture::RGBA_FORMAT);
    }

    #[test]
    fn a_tile_takes_the_newest_picture_for_its_target_once() {
        let (camera, screen) = (target(VideoTrack::Camera), target(VideoTrack::Screen));
        let mut frames = TileFrames::default();
        show(&mut frames, &camera, rgba(1)).unwrap();
        show(&mut frames, &camera, rgba(2)).unwrap();
        show(&mut frames, &screen, rgba(3)).unwrap();
        assert_eq!(pixels(frames.take(&camera)), vec![2; 16]);
        assert!(frames.take(&camera).is_none(), "a picture is taken once");
        assert_eq!(pixels(frames.take(&screen)), vec![3; 16]);
    }

    #[test]
    fn a_cleared_target_has_nothing_waiting() {
        let camera = target(VideoTrack::Camera);
        let mut frames = TileFrames::default();
        show(&mut frames, &camera, rgba(1)).unwrap();
        frames.clear(&camera);
        assert!(frames.take(&camera).is_none());
    }
}
