//! The call's video pictures, kept per track until the renderer draws them.
//!
//! The core hands over each decoded picture in the decoder's own buffer, and [`VideoFrames`]
//! keeps the newest one per track as it came: the tile uploads it straight from there. A GPU
//! frame (a DMA-BUF the decoder lends) never reaches memory: the [`GpuSlot`] imports it on iced's own wgpu device,
//! converts it to RGBA there, and keeps the texture; the track's picture is then a
//! [`PictureFormat::Gpu`] marker with no planes, which the tile shader draws from that texture
//! (spec 017 T071). The slot refuses what it cannot import, the core counts the refusal, and
//! that track is sent as CPU pictures from then on: a device iced created without
//! DMA-BUF import, a GPU other than the decoder's, a frame the driver will not take, any
//! non-Linux build, or a frame that arrives before iced has rendered a tile.

use std::sync::Arc;

use iced::time::Instant;
use photon_api::frames::{
    CpuPicture, FrameSink, FrameTarget, GpuFrame, GpuImport, PixelFormat, Planes,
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

/// One kept picture.
#[derive(Debug)]
pub struct Picture {
    pub format: PictureFormat,
    pub width: u32,
    pub height: u32,
    /// Different for every picture kept, so the renderer uploads each one once.
    pub generation: u64,
    /// The decoder's own buffer; `None` for a [`PictureFormat::Gpu`] picture.
    pixels: Option<CpuPicture>,
}

impl Picture {
    /// The planes as the decoder laid them out, each row padded to its plane's stride. Rgba:
    /// one plane. I420: Y, U and V. `None` for a [`PictureFormat::Gpu`] picture.
    #[must_use]
    pub fn planes(&self) -> Option<Planes<'_>> {
        self.pixels.as_ref().map(CpuPicture::planes)
    }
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

    fn show_picture(&mut self, target: &FrameTarget, picture: CpuPicture) {
        let format = match picture.format() {
            PixelFormat::I420 => PictureFormat::I420,
            PixelFormat::Rgba => PictureFormat::Rgba,
            other @ PixelFormat::Nv12 => {
                tracing::warn!(track = ?target.track, format = ?other, "the call area does not draw this picture format");
                return;
            }
        };
        self.generation = self.generation.wrapping_add(1);
        self.keep(
            target,
            Picture {
                format,
                width: picture.width(),
                height: picture.height(),
                generation: self.generation,
                pixels: Some(picture),
            },
        );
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
                        generation: self.generation,
                        pixels: None,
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
