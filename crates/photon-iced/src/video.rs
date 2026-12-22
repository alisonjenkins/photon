//! The call's video pictures, kept per track until the renderer draws them.
//!
//! The core lends each decoded picture for one call only, so [`VideoFrames`] copies it out,
//! dropping any row padding, and keeps the newest one per track. A GPU frame (a DMA-BUF the
//! decoder lends) is not copied: the [`GpuSlot`] imports it on iced's own wgpu device,
//! converts it to RGBA there, and keeps the texture; the track's picture is then a
//! [`PictureFormat::Gpu`] marker with no planes, which the tile shader draws from that texture
//! (spec 017 T071). The slot refuses what it cannot import, the core counts the refusal, and
//! that track is sent as CPU pictures from then on: a device iced created without
//! DMA-BUF import, a GPU other than the decoder's, a frame the driver will not take, any
//! non-Linux build, or a frame that arrives before iced has rendered a tile.

use std::sync::Arc;

use iced::time::Instant;
use photon_api::frames::{
    FrameSink, FrameTarget, GpuFrame, GpuImport, LentPicture, PixelFormat, Plane,
};

use crate::gpu::GpuSlot;
use crate::visibility::TileSights;

/// The pixel layouts the call area draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureFormat {
    /// One plane, four bytes per pixel.
    Rgba,
    /// Planar Y, U, V; U and V at half width and height, rounded up.
    I420,
    /// Already converted to RGBA on the GPU, in the texture the [`GpuSlot`](crate::gpu::GpuSlot)
    /// keeps for the track. The picture has no planes.
    Gpu,
}

/// One kept picture: its planes with no row padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub format: PictureFormat,
    pub width: u32,
    pub height: u32,
    /// Rgba: one plane of `width * 4` byte rows. I420: Y, U and V.
    pub planes: Vec<Vec<u8>>,
    /// Different for every picture kept, so the renderer uploads each one once.
    pub generation: u64,
}

/// Why a lent picture was not kept.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Unkept {
    #[error("the call area does not draw {0:?} pictures")]
    Format(PixelFormat),
    #[error("{format:?} picture has {got} planes, expected {expected}")]
    PlaneCount {
        format: PixelFormat,
        got: usize,
        expected: usize,
    },
    #[error(
        "plane {plane} is {len} bytes, too short for {rows} rows of {row} bytes at stride {stride}"
    )]
    ShortPlane {
        plane: usize,
        len: usize,
        rows: usize,
        row: usize,
        stride: usize,
    },
}

/// The newest picture of each video track in the call.
#[derive(Debug, Default)]
pub struct VideoFrames {
    kept: Vec<(FrameTarget, Arc<Picture>)>,
    generation: u64,
    gpu: GpuSlot,
    sights: TileSights,
}

impl VideoFrames {
    /// Where GPU frames are imported and their textures kept; tiles draw from it.
    #[must_use]
    pub const fn gpu(&self) -> &GpuSlot {
        &self.gpu
    }

    /// Which tiles can be seen; each tile says so as it is drawn.
    #[must_use]
    pub const fn sights(&self) -> &TileSights {
        &self.sights
    }

    /// The newest picture shown for `target`, if any.
    #[must_use]
    pub fn picture(&self, target: &FrameTarget) -> Option<&Arc<Picture>> {
        self.kept
            .iter()
            .find(|(kept, _)| kept == target)
            .map(|(_, picture)| picture)
    }

    /// Every track with a picture, in the order they first showed one.
    pub fn pictures(&self) -> impl Iterator<Item = (&FrameTarget, &Arc<Picture>)> {
        self.kept.iter().map(|(target, picture)| (target, picture))
    }

    fn keep(&mut self, target: &FrameTarget, picture: Picture) {
        self.sights.arrived(target, Instant::now());
        let picture = Arc::new(picture);
        match self.kept.iter_mut().find(|(kept, _)| kept == target) {
            Some((_, slot)) => *slot = picture,
            None => self.kept.push((target.clone(), picture)),
        }
    }
}

impl FrameSink for VideoFrames {
    type Gpu = ();

    fn show_picture(&mut self, target: &FrameTarget, picture: LentPicture<'_>) {
        self.generation = self.generation.wrapping_add(1);
        match unpad(&picture, self.generation) {
            Ok(kept) => self.keep(target, kept),
            Err(reason) => {
                tracing::warn!(track = ?target.track, %reason, "could not keep a video picture");
            }
        }
    }

    fn show_gpu_frame(&mut self, target: &FrameTarget, frame: GpuFrame) -> GpuImport {
        match self.gpu.show(target, frame) {
            Ok((width, height)) => {
                self.generation = self.generation.wrapping_add(1);
                self.keep(
                    target,
                    Picture {
                        format: PictureFormat::Gpu,
                        width,
                        height,
                        planes: Vec::new(),
                        generation: self.generation,
                    },
                );
                GpuImport::Imported
            }
            Err(reason) => GpuImport::Refused(reason),
        }
    }

    fn clear(&mut self, target: &FrameTarget) {
        self.kept.retain(|(kept, _)| kept != target);
        self.gpu.clear(target);
        self.sights.forget(target);
    }
}

/// Copy `picture`'s planes out of the lent buffer without their row padding.
///
/// # Errors
///
/// [`Unkept`] when the format is not drawn here or a plane is shorter than its geometry.
pub fn unpad(picture: &LentPicture<'_>, generation: u64) -> Result<Picture, Unkept> {
    let width = to_usize(picture.width());
    let height = to_usize(picture.height());
    let (format, shapes): (_, &[(usize, usize)]) = match picture.format() {
        PixelFormat::Rgba => (PictureFormat::Rgba, &[(width.saturating_mul(4), height)]),
        PixelFormat::I420 => {
            let (half_w, half_h) = (width.div_ceil(2), height.div_ceil(2));
            (
                PictureFormat::I420,
                &[(width, height), (half_w, half_h), (half_w, half_h)],
            )
        }
        other @ PixelFormat::Nv12 => return Err(Unkept::Format(other)),
    };
    let planes = picture.planes();
    if planes.len() != shapes.len() {
        return Err(Unkept::PlaneCount {
            format: picture.format(),
            got: planes.len(),
            expected: shapes.len(),
        });
    }
    let planes = planes
        .iter()
        .zip(shapes)
        .enumerate()
        .map(|(index, (plane, &(row, rows)))| rows_of(index, plane, row, rows))
        .collect::<Result<_, _>>()?;
    Ok(Picture {
        format,
        width: picture.width(),
        height: picture.height(),
        planes,
        generation,
    })
}

fn rows_of(index: usize, plane: &Plane<'_>, row: usize, rows: usize) -> Result<Vec<u8>, Unkept> {
    let short = || Unkept::ShortPlane {
        plane: index,
        len: plane.data.len(),
        rows,
        row,
        stride: plane.stride,
    };
    if plane.stride < row {
        return Err(short());
    }
    let mut out = Vec::with_capacity(row.saturating_mul(rows));
    for start in (0..rows).map(|r| r.saturating_mul(plane.stride)) {
        let bytes = plane
            .data
            .get(start..start.saturating_add(row))
            .ok_or_else(short)?;
        out.extend_from_slice(bytes);
    }
    Ok(out)
}

fn to_usize(side: u32) -> usize {
    usize::try_from(side).unwrap_or(usize::MAX)
}
