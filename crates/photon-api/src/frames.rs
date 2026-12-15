//! Video frames and zero copy (contracts/frames.md, research R8).
//!
//! No owned frame type exists: a frame is lent for one call. A GUI that wants to keep it
//! uploads it to its GPU during the call. The core validates geometry (sizes, strides,
//! buffer lengths) before any call, which is why only the core can build these types.
//!
//! `photon-api` names no wgpu type: each GUI imports on its own wgpu version.

use std::fmt;

use crate::ids::{DeviceId, UserId};

/// Which video track of a participant a frame belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoTrack {
    Camera,
    Screen,
}

/// Which tile a frame is for.
///
/// Spec 016 names `ParticipantId` from `elementium-platform` here; photon-api may depend on
/// `elementium-types` only, so the target is built from the contract's own ids.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FrameTarget {
    pub user: UserId,
    pub device: DeviceId,
    pub track: VideoTrack,
}

/// How the planes of a [`LentPicture`] are laid out.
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

/// A decoded picture on the CPU, valid for one [`FrameSink::show_picture`] call.
#[derive(Debug, Clone, Copy)]
pub struct LentPicture<'a> {
    format: PixelFormat,
    width: u32,
    height: u32,
    planes: &'a [Plane<'a>],
}

impl<'a> LentPicture<'a> {
    /// Lend a picture the core has already validated.
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub const fn new(
        format: PixelFormat,
        width: u32,
        height: u32,
        planes: &'a [Plane<'a>],
    ) -> Self {
        Self {
            format,
            width,
            height,
            planes,
        }
    }

    #[must_use]
    pub const fn format(&self) -> PixelFormat {
        self.format
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    #[must_use]
    pub const fn planes(&self) -> &'a [Plane<'a>] {
        self.planes
    }
}

/// One plane of a GPU buffer.
#[derive(Debug, Clone, Copy)]
pub struct GpuPlane<'a> {
    /// The DMA-BUF, borrowed: the GUI imports it or copies on the GPU, never keeps the fd.
    #[cfg(unix)]
    pub fd: std::os::fd::BorrowedFd<'a>,
    pub offset: u32,
    pub stride: u32,
    #[cfg(not(unix))]
    pub marker: std::marker::PhantomData<&'a ()>,
}

/// A decoded picture in GPU memory, valid for one [`FrameSink::show_gpu_frame`] call.
#[derive(Debug, Clone, Copy)]
pub struct GpuFrame<'a> {
    fourcc: u32,
    modifier: u64,
    width: u32,
    height: u32,
    planes: &'a [GpuPlane<'a>],
}

impl<'a> GpuFrame<'a> {
    /// Lend a buffer the core has already validated.
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub const fn new(
        fourcc: u32,
        modifier: u64,
        width: u32,
        height: u32,
        planes: &'a [GpuPlane<'a>],
    ) -> Self {
        Self {
            fourcc,
            modifier,
            width,
            height,
            planes,
        }
    }

    #[must_use]
    pub const fn fourcc(&self) -> u32 {
        self.fourcc
    }

    #[must_use]
    pub const fn modifier(&self) -> u64 {
        self.modifier
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    #[must_use]
    pub const fn planes(&self) -> &'a [GpuPlane<'a>] {
        self.planes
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

    fn show_picture(&mut self, target: &FrameTarget, picture: LentPicture<'_>);

    /// Hardware path: import the buffer on the GUI's own device, or refuse with a reason.
    fn show_gpu_frame(&mut self, target: &FrameTarget, frame: GpuFrame<'_>) -> GpuImport;

    /// The track ended; drop whatever is shown for it.
    fn clear(&mut self, target: &FrameTarget);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing)]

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

        fn show_picture(&mut self, _: &FrameTarget, picture: LentPicture<'_>) {
            let bytes = picture.planes().iter().map(|plane| plane.data.len()).sum();
            self.pictures
                .push((picture.format(), picture.width(), picture.height(), bytes));
        }

        fn show_gpu_frame(&mut self, _: &FrameTarget, frame: GpuFrame<'_>) -> GpuImport {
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
    fn a_picture_is_lent_without_copying_its_planes() {
        let y = [0_u8; 16];
        let u = [0_u8; 4];
        let v = [0_u8; 4];
        let planes = [
            Plane {
                data: &y,
                stride: 4,
            },
            Plane {
                data: &u,
                stride: 2,
            },
            Plane {
                data: &v,
                stride: 2,
            },
        ];
        let picture = LentPicture::new(PixelFormat::I420, 4, 4, &planes);
        assert_eq!(picture.planes().len(), PixelFormat::I420.plane_count());
        assert!(std::ptr::eq(picture.planes()[0].data.as_ptr(), y.as_ptr()));

        let mut sink = Recorder::default();
        sink.show_picture(&target(), picture);
        assert_eq!(sink.pictures, [(PixelFormat::I420, 4, 4, 24)]);
    }

    #[test]
    fn plane_counts_match_the_formats() {
        assert_eq!(PixelFormat::I420.plane_count(), 3);
        assert_eq!(PixelFormat::Nv12.plane_count(), 2);
        assert_eq!(PixelFormat::Rgba.plane_count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_gpu_frame_is_imported_or_refused_with_a_named_reason() {
        use std::os::fd::AsFd;

        let stdin = std::io::stdin();
        let planes = [GpuPlane {
            fd: stdin.as_fd(),
            offset: 0,
            stride: 256,
        }];
        let frame = GpuFrame::new(0x3231_564e, 0, 64, 64, &planes);

        let mut accepting = Recorder::default();
        assert_eq!(
            accepting.show_gpu_frame(&target(), frame),
            GpuImport::Imported
        );

        let mut refusing = Recorder {
            refuse: Some(GpuRefusal::UnsupportedModifier),
            ..Recorder::default()
        };
        assert_eq!(
            refusing.show_gpu_frame(&target(), frame),
            GpuImport::Refused(GpuRefusal::UnsupportedModifier)
        );
        assert_eq!(refusing.gpu, [(0x3231_564e, 0)]);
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
