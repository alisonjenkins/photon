//! Video frames and zero copy (contracts/frames.md, research R8).
//!
//! A CPU picture is handed over whole: the GUI owns the decoder's buffer and keeps it for as
//! long as it likes. A GPU frame is a lease on a decoder surface instead: the GUI owns it until its GPU
//! work on the buffer completes, and dropping it hands the surface back. The core validates
//! geometry (sizes, strides, buffer lengths) first, which is why only the core can build
//! these types.
//!
//! `photon-api` names no wgpu type: each GUI imports on its own wgpu version.

use std::fmt;
use std::ops::Deref;

use photon_types::dmabuf::{DmaBufLease, LeaseKey};
use photon_types::{I420Frame, VideoFrame};

use crate::ids::{DeviceId, UserId};

/// Which video track of a participant a frame belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoTrack {
    Camera,
    Screen,
}

/// Which tile a frame is for.
///
/// Spec 016 names `ParticipantId` from `photon-platform` here; photon-api may depend on
/// `photon-types` only, so the target is built from the contract's own ids.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FrameTarget {
    pub user: UserId,
    pub device: DeviceId,
    pub track: VideoTrack,
}

/// How a video tile stands on screen, as the GUI last drew it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TileSight {
    /// Pictures come for it and none is drawn: its window is hidden, or something else has its
    /// place on screen.
    Hidden,
    /// Its picture is drawn this large, in physical pixels.
    Drawn { width: u32, height: u32 },
}

/// How the planes of a [`CpuPicture`] are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelFormat {
    /// Planar Y, U, V; U and V at half width and height.
    I420,
    /// Y plane, then interleaved U and V at half height.
    Nv12,
    /// One plane, four bytes per pixel.
    Rgba,
}

impl PixelFormat {
    /// How many planes a picture in this format has.
    #[must_use]
    pub const fn plane_count(self) -> usize {
        match self {
            Self::I420 => 3,
            Self::Nv12 => 2,
            Self::Rgba => 1,
        }
    }
}

/// One plane of a picture: its bytes and the distance in bytes between rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plane<'a> {
    pub data: &'a [u8],
    pub stride: usize,
}

/// A decoded picture in CPU memory: the decoder's own buffer, moved to the GUI.
///
/// The GUI owns it, so it can keep the picture until its renderer uploads it without copying
/// the pixels first.
#[derive(Debug)]
pub struct CpuPicture {
    pixels: Pixels,
}

/// The layouts a [`CpuPicture`] comes in.
#[derive(Debug)]
#[cfg_attr(
    not(any(test, feature = "implementor")),
    expect(dead_code, reason = "only the core makes a picture")
)]
enum Pixels {
    I420(I420Frame),
    Rgba(VideoFrame),
}

impl CpuPicture {
    /// Hand on an I420 picture the core has already validated.
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub const fn i420(frame: I420Frame) -> Self {
        Self {
            pixels: Pixels::I420(frame),
        }
    }

    /// Hand on an RGBA picture the core has already validated.
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub const fn rgba(frame: VideoFrame) -> Self {
        Self {
            pixels: Pixels::Rgba(frame),
        }
    }

    #[must_use]
    pub const fn format(&self) -> PixelFormat {
        match self.pixels {
            Pixels::I420(_) => PixelFormat::I420,
            Pixels::Rgba(_) => PixelFormat::Rgba,
        }
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        match &self.pixels {
            Pixels::I420(frame) => frame.width(),
            Pixels::Rgba(frame) => frame.width,
        }
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        match &self.pixels {
            Pixels::I420(frame) => frame.height(),
            Pixels::Rgba(frame) => frame.height,
        }
    }

    /// The planes, in the format's order, each with any row padding the decoder left.
    #[must_use]
    pub fn planes(&self) -> Planes<'_> {
        match &self.pixels {
            Pixels::I420(frame) => Planes::Three([
                Plane {
                    data: frame.y(),
                    stride: frame.y_stride(),
                },
                Plane {
                    data: frame.u(),
                    stride: frame.uv_stride(),
                },
                Plane {
                    data: frame.v(),
                    stride: frame.uv_stride(),
                },
            ]),
            Pixels::Rgba(frame) => Planes::One([Plane {
                data: &frame.data,
                stride: usize::try_from(frame.width)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(4),
            }]),
        }
    }
}

/// A [`CpuPicture`]'s planes, read as a slice. They live on the stack.
#[derive(Debug, Clone, Copy)]
pub enum Planes<'a> {
    One([Plane<'a>; 1]),
    Three([Plane<'a>; 3]),
}

impl<'a> Deref for Planes<'a> {
    type Target = [Plane<'a>];

    fn deref(&self) -> &Self::Target {
        match self {
            Self::One(planes) => planes,
            Self::Three(planes) => planes,
        }
    }
}

/// One plane of a GPU buffer.
#[derive(Debug, Clone, Copy)]
pub struct GpuPlane<'a> {
    /// The DMA-BUF, borrowed from its [`GpuFrame`]: dup it to keep it past the frame.
    #[cfg(unix)]
    pub fd: std::os::fd::BorrowedFd<'a>,
    pub offset: u32,
    pub stride: u32,
    #[cfg(not(unix))]
    pub marker: std::marker::PhantomData<&'a ()>,
}

/// A decoded picture in GPU memory, leased from its decoder.
///
/// The decoder does not reuse the surface while the frame lives. Drop it once the GPU has
/// finished reading the buffer, not when the read is submitted.
#[derive(Debug)]
pub struct GpuFrame {
    lease: DmaBufLease,
}

impl GpuFrame {
    /// Hand on a lease the core has already validated.
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub const fn new(lease: DmaBufLease) -> Self {
        Self { lease }
    }

    #[must_use]
    pub const fn fourcc(&self) -> u32 {
        self.lease.layout().fourcc
    }

    #[must_use]
    pub const fn modifier(&self) -> u64 {
        self.lease.layout().modifier
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.lease.layout().width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.lease.layout().height
    }

    /// The decoder surface and session this frame holds; a GUI can key an import cache on
    /// it, since the decoder re-lends the same buffers.
    #[must_use]
    pub const fn key(&self) -> LeaseKey {
        self.lease.key()
    }

    #[must_use]
    pub fn plane_count(&self) -> usize {
        self.lease.planes().len()
    }

    /// The planes, in order.
    #[cfg(unix)]
    pub fn planes(&self) -> impl Iterator<Item = GpuPlane<'_>> + '_ {
        self.lease.planes().iter().filter_map(|plane| {
            Some(GpuPlane {
                fd: self.lease.fd(plane.object)?,
                offset: plane.offset,
                stride: plane.pitch,
            })
        })
    }
}

/// Why a GUI did not import a GPU frame. There is no bare boolean, so skipping GPU import
/// is visible in code and in telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GpuRefusal {
    /// The GUI's device cannot import external memory.
    NoExternalMemory,
    /// The device cannot import this DRM format modifier.
    UnsupportedModifier,
    /// GPU import is not built for this platform.
    NotOnThisPlatform,
    /// The GUI cannot draw this pixel layout (fourcc, or its plane count).
    UnsupportedFormat,
    /// The planes do not fit their buffers, or the frame is larger than the device allows.
    BadLayout,
    /// The GUI's GPU did not finish drawing the frame while it was lent.
    GpuTimeout,
    /// The GUI has not connected its GPU device yet. The only refusal that is not for good:
    /// the track keeps sending GPU frames, and the next one is tried once the device is in.
    NotReady,
}

impl GpuRefusal {
    /// Whether the track should send pictures from now on. Only [`Self::NotReady`] passes.
    #[must_use]
    pub const fn is_final(self) -> bool {
        !matches!(self, Self::NotReady)
    }
}

impl fmt::Display for GpuRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoExternalMemory => "the GPU device cannot import external memory",
            Self::UnsupportedModifier => "the GPU device cannot import this buffer modifier",
            Self::NotOnThisPlatform => "GPU frame import is not built for this platform",
            Self::UnsupportedFormat => "the GUI cannot draw this GPU frame's pixel format",
            Self::BadLayout => "the GPU frame's planes do not fit their buffers or the device",
            Self::GpuTimeout => "the GPU did not finish drawing the frame in time",
            Self::NotReady => "the GUI's GPU device is not connected yet",
        })
    }
}

/// What a GUI did with a GPU frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum GpuImport {
    Imported,
    /// The core counts the refusal and sends CPU pictures for this track from then on.
    Refused(GpuRefusal),
}

/// Where decoded video goes. Every method is required.
pub trait FrameSink {
    /// The GUI's own GPU context; never a type from photon-api.
    type Gpu;

    /// A picture in memory. The GUI owns it and drops it when it is done with the pixels.
    fn show_picture(&mut self, target: &FrameTarget, picture: CpuPicture);

    /// Hardware path: import the buffer on the GUI's own device, or refuse with a reason.
    /// The GUI owns `frame` and drops it once its GPU work on the buffer completes.
    fn show_gpu_frame(&mut self, target: &FrameTarget, frame: GpuFrame) -> GpuImport;

    /// The track ended; drop whatever is shown for it.
    fn clear(&mut self, target: &FrameTarget);
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::indexing_slicing, clippy::expect_used)]

    #[cfg(unix)]
    use photon_types::dmabuf::LeaseReturns;

    use super::*;

    #[derive(Default)]
    struct Recorder {
        pictures: Vec<(PixelFormat, u32, u32, usize)>,
        gpu: Vec<(u32, u64)>,
        cleared: Vec<FrameTarget>,
        refuse: Option<GpuRefusal>,
    }

    impl FrameSink for Recorder {
        type Gpu = ();

        fn show_picture(&mut self, _: &FrameTarget, picture: CpuPicture) {
            let bytes = picture.planes().iter().map(|plane| plane.data.len()).sum();
            self.pictures
                .push((picture.format(), picture.width(), picture.height(), bytes));
        }

        fn show_gpu_frame(&mut self, _: &FrameTarget, frame: GpuFrame) -> GpuImport {
            self.gpu.push((frame.fourcc(), frame.modifier()));
            self.refuse.map_or(GpuImport::Imported, GpuImport::Refused)
        }

        fn clear(&mut self, target: &FrameTarget) {
            self.cleared.push(target.clone());
        }
    }

    fn target() -> FrameTarget {
        FrameTarget {
            user: UserId::new("@a:example.org"),
            device: DeviceId::new("DEVICE"),
            track: VideoTrack::Camera,
        }
    }

    #[test]
    fn an_i420_picture_is_the_decoders_buffer_at_its_strides() {
        // 3x3 with rows padded to 4 (luma) and 3 (chroma) bytes.
        let data = vec![0_u8; 4 * 3 + 2 * 3 * 2];
        let decoded = data.as_ptr();
        let frame = I420Frame::from_padded(3, 3, data, 4, 3, 0).expect("a valid frame");

        let picture = CpuPicture::i420(frame);

        assert_eq!(picture.planes().len(), PixelFormat::I420.plane_count());
        let shapes: Vec<_> = picture
            .planes()
            .iter()
            .map(|plane| (plane.data.len(), plane.stride))
            .collect();
        assert_eq!(shapes, [(12, 4), (6, 3), (6, 3)]);
        assert!(std::ptr::eq(picture.planes()[0].data.as_ptr(), decoded));

        let mut sink = Recorder::default();
        sink.show_picture(&target(), picture);
        assert_eq!(sink.pictures, [(PixelFormat::I420, 3, 3, 24)]);
    }

    #[test]
    fn an_rgba_picture_is_one_plane_of_four_bytes_a_pixel() {
        let picture = CpuPicture::rgba(VideoFrame {
            width: 3,
            height: 2,
            data: (0..24).collect(),
            timestamp_us: 0,
        });
        assert_eq!(picture.format(), PixelFormat::Rgba);
        assert_eq!((picture.width(), picture.height()), (3, 2));
        assert_eq!(picture.planes().len(), PixelFormat::Rgba.plane_count());
        assert_eq!(picture.planes()[0].stride, 12);
        assert_eq!(picture.planes()[0].data, (0..24).collect::<Vec<u8>>());
    }

    #[test]
    fn plane_counts_match_the_formats() {
        assert_eq!(PixelFormat::I420.plane_count(), 3);
        assert_eq!(PixelFormat::Nv12.plane_count(), 2);
        assert_eq!(PixelFormat::Rgba.plane_count(), 1);
    }

    #[cfg(unix)]
    pub fn lease(returns: &LeaseReturns, surface: u32) -> GpuFrame {
        use photon_types::dmabuf::{DmaBufLayout, DmaBufPlane};

        let fd = std::fs::File::open("/dev/null").expect("open /dev/null");
        let lease = returns
            .lend(
                LeaseKey {
                    generation: 1,
                    surface,
                },
                DmaBufLayout {
                    fourcc: 0x3231_564e,
                    modifier: 0x0100_0000_0000_0001,
                    width: 64,
                    height: 64,
                },
                vec![fd.into()],
                &[
                    DmaBufPlane {
                        object: 0,
                        offset: 0,
                        pitch: 256,
                    },
                    DmaBufPlane {
                        object: 0,
                        offset: 16_384,
                        pitch: 256,
                    },
                ],
            )
            .expect("a valid lease");
        GpuFrame::new(lease)
    }

    #[cfg(unix)]
    #[test]
    fn a_gpu_frame_shows_its_leased_layout() {
        let returns = LeaseReturns::default();
        let frame = lease(&returns, 7);
        assert_eq!(
            (
                frame.fourcc(),
                frame.width(),
                frame.height(),
                frame.key().surface
            ),
            (0x3231_564e, 64, 64, 7)
        );
        let offsets: Vec<u32> = frame.planes().map(|plane| plane.offset).collect();
        assert_eq!(offsets, [0, 16_384]);
        assert_eq!(frame.plane_count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn a_gpu_frame_is_imported_or_refused_with_a_named_reason() {
        let returns = LeaseReturns::default();

        let mut accepting = Recorder::default();
        assert_eq!(
            accepting.show_gpu_frame(&target(), lease(&returns, 1)),
            GpuImport::Imported
        );

        let mut refusing = Recorder {
            refuse: Some(GpuRefusal::UnsupportedModifier),
            ..Recorder::default()
        };
        assert_eq!(
            refusing.show_gpu_frame(&target(), lease(&returns, 2)),
            GpuImport::Refused(GpuRefusal::UnsupportedModifier)
        );
        assert_eq!(refusing.gpu, [(0x3231_564e, 0x0100_0000_0000_0001)]);
    }

    #[cfg(unix)]
    #[test]
    fn dropping_a_gpu_frame_hands_its_surface_back() {
        let returns = LeaseReturns::default();
        let frame = lease(&returns, 3);
        assert_eq!(returns.returned().count(), 0, "the frame still holds it");
        drop(frame);
        let back: Vec<u32> = returns.returned().map(|key| key.surface).collect();
        assert_eq!(back, [3]);
    }

    #[test]
    fn every_refusal_has_its_own_message() {
        let all = [
            GpuRefusal::NoExternalMemory,
            GpuRefusal::UnsupportedModifier,
            GpuRefusal::NotOnThisPlatform,
            GpuRefusal::UnsupportedFormat,
            GpuRefusal::BadLayout,
            GpuRefusal::GpuTimeout,
            GpuRefusal::NotReady,
        ];
        let messages: std::collections::HashSet<String> =
            all.iter().map(ToString::to_string).collect();
        assert_eq!(messages.len(), all.len());
    }

    #[test]
    fn clear_names_the_track() {
        let mut sink = Recorder::default();
        sink.clear(&target());
        assert_eq!(sink.cleared, [target()]);
    }
}
