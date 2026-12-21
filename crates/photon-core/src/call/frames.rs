//! Decoded video to the GUI (contracts/frames.md).
//!
//! The core checks a picture's geometry once, here, and lends its planes to the GUI's
//! [`FrameSink`] for one call. Nothing on this path allocates: the planes are slices of the
//! decoder's buffer and the plane table lives on the stack.

use elementium_platform::call_media::{ParticipantId, TrackKind};
use elementium_platform::{FrameSlot, SlotFrame};
use elementium_types::dmabuf::DmaBufLease;
use elementium_types::{I420Frame, VideoFrame, VideoPicture};
use photon_api::frames::{
    FrameSink, FrameTarget, GpuFrame, GpuImport, GpuRefusal, LentPicture, PixelFormat, Plane,
    VideoTrack,
};
use photon_api::ids::{DeviceId, UserId};

/// The largest texture side every GUI can allocate (the wgpu default limit).
pub const MAX_TEXTURE_SIDE: u32 = 8192;

/// The tile `who`'s `kind` of video is shown on; `None` for audio.
#[must_use]
pub fn target_of(who: &ParticipantId, kind: TrackKind) -> Option<FrameTarget> {
    let track = match kind {
        TrackKind::Camera => VideoTrack::Camera,
        TrackKind::Screen => VideoTrack::Screen,
        TrackKind::Microphone | TrackKind::ScreenAudio => return None,
    };
    Some(target(who, track))
}

/// The tile `who`'s `track` is shown on.
#[must_use]
pub fn target(who: &ParticipantId, track: VideoTrack) -> FrameTarget {
    FrameTarget {
        user: UserId::new(who.user_id.as_str()),
        device: DeviceId::new(who.device_id.as_str()),
        track,
    }
}

/// Why a picture was not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Rejected {
    #[error("the picture has an empty side")]
    Empty,
    #[error("the picture is larger than {MAX_TEXTURE_SIDE} on a side")]
    TooLarge,
    #[error("the picture's buffer does not match its size")]
    Malformed,
    /// A camera's JPEG, which the call pipeline decodes before anything is shown.
    #[error("the picture is still compressed")]
    Compressed,
    /// The GUI did not import a GPU frame; the track gets pictures from now on.
    #[error("the GUI refused a GPU frame: {0}")]
    GpuRefused(GpuRefusal),
}

/// Show the frame waiting in `slot` on `target`, and count which path it took.
///
/// A GPU frame goes to the sink as a lease it owns. If the core rejects it or the sink
/// refuses it for good, the slot is told to take pictures from now on, so the decoder copies
/// the next frames to memory instead. A sink whose GPU device is not connected yet only drops
/// this frame; the next one is offered to it again.
///
/// # Errors
///
/// [`Rejected`] as for [`show`], or [`Rejected::GpuRefused`] with the sink's reason.
pub fn show_frame(
    sink: &mut impl FrameSink,
    target: &FrameTarget,
    slot: &FrameSlot,
    frame: SlotFrame,
) -> Result<(), Rejected> {
    match frame {
        SlotFrame::Picture(picture) => {
            show(sink, target, &picture)?;
            slot.count_cpu_copy();
            Ok(())
        }
        SlotFrame::Gpu(lease) => {
            let shown = show_gpu(sink, target, lease);
            match shown {
                Ok(()) => slot.count_gpu_import(),
                Err(Rejected::GpuRefused(reason)) if !reason.is_final() => {}
                Err(_) => slot.refuse_gpu_frames(),
            }
            shown
        }
    }
}

fn show_gpu(
    sink: &mut impl FrameSink,
    target: &FrameTarget,
    lease: DmaBufLease,
) -> Result<(), Rejected> {
    let layout = lease.layout();
    sides(layout.width, layout.height)?;
    match sink.show_gpu_frame(target, GpuFrame::new(lease)) {
        GpuImport::Imported => Ok(()),
        GpuImport::Refused(reason) => Err(Rejected::GpuRefused(reason)),
    }
}

/// Lend `picture` to `sink` for `target`, once its geometry has been checked.
///
/// # Errors
///
/// [`Rejected`] when the picture is empty, larger than [`MAX_TEXTURE_SIDE`], still
/// compressed, or its buffer disagrees with its geometry. The sink is not called then.
pub fn show(
    sink: &mut impl FrameSink,
    target: &FrameTarget,
    picture: &VideoPicture,
) -> Result<(), Rejected> {
    match picture {
        VideoPicture::Rgba(frame) => rgba(sink, target, frame),
        VideoPicture::I420(frame) => i420(sink, target, frame),
        VideoPicture::Mjpeg(_) => Err(Rejected::Compressed),
    }
}

const fn sides(width: u32, height: u32) -> Result<(), Rejected> {
    if width == 0 || height == 0 {
        return Err(Rejected::Empty);
    }
    if width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
        return Err(Rejected::TooLarge);
    }
    Ok(())
}

fn rgba(
    sink: &mut impl FrameSink,
    target: &FrameTarget,
    frame: &VideoFrame,
) -> Result<(), Rejected> {
    let (width, height) = (frame.width, frame.height);
    sides(width, height)?;
    // Both sides are at most MAX_TEXTURE_SIDE, so neither product overflows.
    let stride = usize::try_from(width)
        .ok()
        .and_then(|w| w.checked_mul(4))
        .ok_or(Rejected::TooLarge)?;
    let bytes = usize::try_from(height)
        .ok()
        .and_then(|h| h.checked_mul(stride))
        .ok_or(Rejected::TooLarge)?;
    if frame.data.len() != bytes {
        return Err(Rejected::Malformed);
    }
    let planes = [Plane {
        data: &frame.data,
        stride,
    }];
    sink.show_picture(
        target,
        LentPicture::new(PixelFormat::Rgba, width, height, &planes),
    );
    Ok(())
}

fn i420(
    sink: &mut impl FrameSink,
    target: &FrameTarget,
    frame: &I420Frame,
) -> Result<(), Rejected> {
    let (width, height) = (frame.width(), frame.height());
    sides(width, height)?;
    let (stride, uv_stride) = (frame.y_stride(), frame.uv_stride());
    let side = usize::try_from(MAX_TEXTURE_SIDE).unwrap_or(usize::MAX);
    if stride > side {
        return Err(Rejected::TooLarge);
    }
    // A chroma row wider than a luma row is no layout a decoder produces; a GUI that packs
    // the planes into one texture of luma-stride rows could not hold it.
    if uv_stride > stride {
        return Err(Rejected::Malformed);
    }
    let rows = usize::try_from(height).map_err(|_| Rejected::TooLarge)?;
    let luma = stride.checked_mul(rows).ok_or(Rejected::TooLarge)?;
    let chroma = uv_stride
        .checked_mul(rows.div_ceil(2))
        .ok_or(Rejected::TooLarge)?;
    let (y, u, v) = (frame.y(), frame.u(), frame.v());
    if y.len() != luma || u.len() != chroma || v.len() != chroma {
        return Err(Rejected::Malformed);
    }
    let planes = [
        Plane { data: y, stride },
        Plane {
            data: u,
            stride: uv_stride,
        },
        Plane {
            data: v,
            stride: uv_stride,
        },
    ];
    sink.show_picture(
        target,
        LentPicture::new(PixelFormat::I420, width, height, &planes),
    );
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "tests build small fixed pictures"
)]
mod tests {
    use super::*;
    use photon_api::frames::{GpuFrame, GpuImport, GpuRefusal};

    /// Each plane's length and stride.
    type Planes = Vec<(usize, usize)>;

    #[derive(Default)]
    struct Recorder {
        shown: Vec<(FrameTarget, PixelFormat, u32, u32, Planes)>,
    }

    impl FrameSink for Recorder {
        type Gpu = ();

        fn show_picture(&mut self, target: &FrameTarget, picture: LentPicture<'_>) {
            let planes = picture
                .planes()
                .iter()
                .map(|plane| (plane.data.len(), plane.stride))
                .collect();
            self.shown.push((
                target.clone(),
                picture.format(),
                picture.width(),
                picture.height(),
                planes,
            ));
        }

        fn show_gpu_frame(&mut self, _: &FrameTarget, _: GpuFrame) -> GpuImport {
            GpuImport::Refused(GpuRefusal::NotOnThisPlatform)
        }

        fn clear(&mut self, _: &FrameTarget) {}
    }

    fn target() -> FrameTarget {
        FrameTarget {
            user: UserId::new("@a:example.org"),
            device: DeviceId::new("DEVICE"),
            track: VideoTrack::Camera,
        }
    }

    fn i420_frame(width: u32, height: u32, y_stride: usize, uv_stride: usize) -> I420Frame {
        let h = usize::try_from(height).unwrap();
        let len = y_stride * h + uv_stride * h.div_ceil(2) * 2;
        let data = (0..len).map(|i| u8::try_from(i % 251).unwrap()).collect();
        I420Frame::from_padded(width, height, data, y_stride, uv_stride, 7).unwrap()
    }

    fn rejection(picture: &VideoPicture) -> Rejected {
        let mut sink = Recorder::default();
        let reason = show(&mut sink, &target(), picture).unwrap_err();
        assert!(sink.shown.is_empty(), "a refused picture reaches no GUI");
        reason
    }

    #[test]
    fn an_i420_picture_is_lent_as_three_planes_at_their_strides() {
        let mut sink = Recorder::default();
        let picture = VideoPicture::I420(i420_frame(60, 30, 64, 40));
        show(&mut sink, &target(), &picture).unwrap();
        assert_eq!(
            sink.shown,
            vec![(
                target(),
                PixelFormat::I420,
                60,
                30,
                vec![(64 * 30, 64), (40 * 15, 40), (40 * 15, 40)]
            )]
        );
    }

    #[test]
    fn the_planes_are_the_decoders_own_bytes() {
        struct Pointer(Option<*const u8>);
        impl FrameSink for Pointer {
            type Gpu = ();
            fn show_picture(&mut self, _: &FrameTarget, picture: LentPicture<'_>) {
                self.0 = picture.planes().first().map(|plane| plane.data.as_ptr());
            }
            fn show_gpu_frame(&mut self, _: &FrameTarget, _: GpuFrame) -> GpuImport {
                GpuImport::Refused(GpuRefusal::NotOnThisPlatform)
            }
            fn clear(&mut self, _: &FrameTarget) {}
        }
        let frame = i420_frame(64, 48, 64, 32);
        let decoded = frame.y().as_ptr();
        let mut sink = Pointer(None);
        show(&mut sink, &target(), &VideoPicture::I420(frame)).unwrap();
        assert_eq!(sink.0, Some(decoded), "no copy between decoder and GUI");
    }

    #[test]
    fn an_rgba_picture_is_lent_as_one_plane_of_four_bytes_a_pixel() {
        let mut sink = Recorder::default();
        let picture = VideoPicture::Rgba(VideoFrame {
            width: 4,
            height: 2,
            data: vec![0; 32],
            timestamp_us: 0,
        });
        show(&mut sink, &target(), &picture).unwrap();
        assert_eq!(
            sink.shown,
            vec![(target(), PixelFormat::Rgba, 4, 2, vec![(32, 16)])]
        );
    }

    #[test]
    fn a_picture_wider_than_a_texture_is_refused() {
        let frame = i420_frame(9000, 2, 9000, 4500);
        assert_eq!(rejection(&VideoPicture::I420(frame)), Rejected::TooLarge);
    }

    #[test]
    fn a_chroma_stride_wider_than_the_luma_stride_is_refused() {
        let frame = i420_frame(16, 16, 16, 32);
        assert_eq!(rejection(&VideoPicture::I420(frame)), Rejected::Malformed);
    }

    #[test]
    fn an_rgba_picture_must_fill_its_buffer() {
        let short = VideoFrame {
            width: 4,
            height: 4,
            data: vec![0; 63],
            timestamp_us: 0,
        };
        assert_eq!(rejection(&VideoPicture::Rgba(short)), Rejected::Malformed);
        let empty = VideoFrame {
            width: 0,
            height: 4,
            data: vec![],
            timestamp_us: 0,
        };
        assert_eq!(rejection(&VideoPicture::Rgba(empty)), Rejected::Empty);
    }

    #[test]
    fn an_rgba_picture_taller_than_a_texture_is_refused() {
        let tall = VideoFrame {
            width: 1,
            height: MAX_TEXTURE_SIDE + 1,
            data: vec![0; 4 * 8193],
            timestamp_us: 0,
        };
        assert_eq!(rejection(&VideoPicture::Rgba(tall)), Rejected::TooLarge);
    }

    #[test]
    fn a_picture_exactly_a_texture_wide_is_lent() {
        let wide = VideoFrame {
            width: MAX_TEXTURE_SIDE,
            height: 1,
            data: vec![0; 4 * usize::try_from(MAX_TEXTURE_SIDE).unwrap()],
            timestamp_us: 0,
        };
        let mut sink = Recorder::default();
        show(&mut sink, &target(), &VideoPicture::Rgba(wide)).unwrap();
        assert_eq!(sink.shown.len(), 1);
        let tall = VideoFrame {
            width: 1,
            height: MAX_TEXTURE_SIDE,
            data: vec![0; 4 * usize::try_from(MAX_TEXTURE_SIDE).unwrap()],
            timestamp_us: 0,
        };
        show(&mut sink, &target(), &VideoPicture::Rgba(tall)).unwrap();
        assert_eq!(sink.shown.len(), 2);
    }

    #[test]
    fn an_i420_luma_stride_exactly_a_texture_wide_is_lent() {
        let frame = i420_frame(2, 2, usize::try_from(MAX_TEXTURE_SIDE).unwrap(), 1);
        let mut sink = Recorder::default();
        show(&mut sink, &target(), &VideoPicture::I420(frame)).unwrap();
        assert_eq!(sink.shown.len(), 1);
    }

    #[test]
    fn an_i420_chroma_stride_equal_to_the_luma_stride_is_lent() {
        let frame = i420_frame(4, 4, 4, 4);
        let mut sink = Recorder::default();
        show(&mut sink, &target(), &VideoPicture::I420(frame)).unwrap();
        assert_eq!(sink.shown.len(), 1);
    }

    /// Compressed bytes are never lent as though they were pixels.
    #[test]
    fn a_compressed_picture_is_refused() {
        let jpeg = elementium_types::MjpegFrame::new(64, 48, vec![0xFF, 0xD8, 0xFF, 0xD9], 0);
        assert_eq!(rejection(&VideoPicture::Mjpeg(jpeg)), Rejected::Compressed);
    }

    #[cfg(unix)]
    mod slot_frames {
        #![allow(clippy::expect_used)]

        use elementium_platform::{FrameCounts, FrameSlot, SlotFrame};
        use elementium_types::dmabuf::{DmaBufLayout, DmaBufPlane, LeaseKey, LeaseReturns};
        use photon_api::frames::{GpuFrame, GpuImport, GpuRefusal};

        use super::*;

        /// Imports or refuses every GPU frame, keeping what it imported.
        struct Gpu {
            refuse: Option<GpuRefusal>,
            imported: Vec<GpuFrame>,
            asked: usize,
        }

        impl Gpu {
            const fn new(refuse: Option<GpuRefusal>) -> Self {
                Self {
                    refuse,
                    imported: Vec::new(),
                    asked: 0,
                }
            }
        }

        impl FrameSink for Gpu {
            type Gpu = ();
            fn show_picture(&mut self, _: &FrameTarget, _: LentPicture<'_>) {}
            fn show_gpu_frame(&mut self, _: &FrameTarget, frame: GpuFrame) -> GpuImport {
                self.asked += 1;
                if let Some(reason) = self.refuse {
                    return GpuImport::Refused(reason);
                }
                self.imported.push(frame);
                GpuImport::Imported
            }
            fn clear(&mut self, _: &FrameTarget) {}
        }

        fn lease(returns: &LeaseReturns, width: u32, planes: usize) -> SlotFrame {
            let fd = std::fs::File::open("/dev/null").expect("open /dev/null");
            let plane = DmaBufPlane {
                object: 0,
                offset: 0,
                pitch: 256,
            };
            SlotFrame::Gpu(
                returns
                    .lend(
                        LeaseKey {
                            generation: 1,
                            surface: 4,
                        },
                        DmaBufLayout {
                            fourcc: 0x3231_564e,
                            modifier: 0,
                            width,
                            height: 64,
                        },
                        vec![fd.into()],
                        &vec![plane; planes],
                    )
                    .expect("a valid lease"),
            )
        }

        #[test]
        fn an_imported_gpu_frame_stays_with_the_gui_and_is_counted() {
            let (returns, slot) = (LeaseReturns::default(), FrameSlot::default());
            let mut sink = Gpu::new(None);
            show_frame(&mut sink, &target(), &slot, lease(&returns, 64, 2)).unwrap();
            assert_eq!(sink.imported.len(), 1);
            assert_eq!(returns.returned().count(), 0, "the GUI holds the surface");
            assert!(slot.takes_gpu_frames());
            assert_eq!(
                slot.frame_counts(),
                FrameCounts {
                    imported_gpu: 1,
                    cpu_copied: 0
                }
            );
        }

        #[test]
        fn a_refused_gpu_frame_turns_the_track_to_pictures_and_hands_its_surface_back() {
            let (returns, slot) = (LeaseReturns::default(), FrameSlot::default());
            let mut sink = Gpu::new(Some(GpuRefusal::UnsupportedModifier));
            assert_eq!(
                show_frame(&mut sink, &target(), &slot, lease(&returns, 64, 2)),
                Err(Rejected::GpuRefused(GpuRefusal::UnsupportedModifier))
            );
            assert!(!slot.takes_gpu_frames());
            assert_eq!(returns.returned().count(), 1);
            assert_eq!(slot.frame_counts(), FrameCounts::default());
        }

        #[test]
        fn a_gpu_frame_before_the_guis_device_connects_keeps_the_track_on_the_gpu() {
            let (returns, slot) = (LeaseReturns::default(), FrameSlot::default());
            let mut sink = Gpu::new(Some(GpuRefusal::NotReady));
            assert_eq!(
                show_frame(&mut sink, &target(), &slot, lease(&returns, 64, 2)),
                Err(Rejected::GpuRefused(GpuRefusal::NotReady))
            );
            assert!(
                slot.takes_gpu_frames(),
                "the next frame is offered to the GPU again"
            );
            assert_eq!(
                returns.returned().count(),
                1,
                "the surface goes back to the decoder"
            );
            assert_eq!(slot.frame_counts(), FrameCounts::default());

            sink.refuse = None;
            show_frame(&mut sink, &target(), &slot, lease(&returns, 64, 2)).unwrap();
            assert_eq!(slot.frame_counts().imported_gpu, 1);
        }

        #[test]
        fn a_gpu_frame_the_gui_cannot_draw_never_reaches_it() {
            let returns = LeaseReturns::default();
            for (width, planes, reason) in [
                (0, 2, Rejected::Empty),
                (MAX_TEXTURE_SIDE + 1, 2, Rejected::TooLarge),
            ] {
                let slot = FrameSlot::default();
                let mut sink = Gpu::new(None);
                assert_eq!(
                    show_frame(&mut sink, &target(), &slot, lease(&returns, width, planes)),
                    Err(reason)
                );
                assert_eq!(sink.asked, 0);
                assert!(!slot.takes_gpu_frames(), "the track falls back to pictures");
            }
            assert_eq!(returns.returned().count(), 2);
        }

        #[test]
        fn a_picture_from_the_slot_is_lent_and_counted_as_a_cpu_copy() {
            let slot = FrameSlot::default();
            let mut sink = Recorder::default();
            let picture = VideoPicture::I420(i420_frame(8, 8, 8, 4));
            show_frame(&mut sink, &target(), &slot, SlotFrame::Picture(picture)).unwrap();
            assert_eq!(sink.shown.len(), 1);
            assert_eq!(slot.frame_counts().cpu_copied, 1);
            assert!(slot.takes_gpu_frames(), "pictures leave the GPU path alone");
        }
    }
}
