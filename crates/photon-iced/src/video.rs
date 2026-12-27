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
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use iced::time::Instant;
use photon_api::frames::{
    CpuPicture, FrameSink, FrameTarget, GpuFrame, GpuImport, GpuRefusal, PixelFormat, Planes,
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

/// The newest picture of one track. Every clone is the same record, so a tile drawn from one
/// draws the picture that came last, also one that came after the tile was built.
#[derive(Debug, Clone)]
pub struct TrackPicture {
    pub width: u32,
    pub height: u32,
    newest: Arc<Mutex<Arc<Picture>>>,
}

impl TrackPicture {
    fn new(picture: Picture) -> Self {
        Self {
            width: picture.width,
            height: picture.height,
            newest: Arc::new(Mutex::new(Arc::new(picture))),
        }
    }

    /// The picture that came last.
    #[must_use]
    pub fn newest(&self) -> Arc<Picture> {
        Arc::clone(&lock(&self.newest))
    }

    fn put(&self, picture: Picture) {
        let picture = Arc::new(picture);
        let last = std::mem::replace(&mut *lock(&self.newest), picture);
        // Freed outside the lock: it may be the last hold on a decoder's buffer.
        drop(last);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The newest picture of each video track in the call.
#[derive(Debug, Default)]
pub struct VideoFrames {
    kept: Vec<(FrameTarget, TrackPicture)>,
    /// What [`Self::in_place`] could not show without changing what the window is built from,
    /// oldest first: a picture, or that the track ended.
    later: Mutex<Vec<(FrameTarget, Option<Picture>)>>,
    generation: AtomicU64,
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
    pub fn picture(&self, target: &FrameTarget) -> Option<&TrackPicture> {
        self.kept
            .iter()
            .find(|(kept, _)| kept == target)
            .map(|(_, picture)| picture)
    }

    /// Every track with a picture, in the order they first showed one.
    pub fn pictures(&self) -> impl Iterator<Item = (&FrameTarget, &TrackPicture)> {
        self.kept.iter().map(|(target, picture)| (target, picture))
    }

    /// Shows pictures in the tiles that are built already.
    #[must_use]
    pub const fn in_place(&self) -> InPlace<'_> {
        InPlace {
            frames: self,
            left_over: false,
        }
    }

    /// Show what [`Self::in_place`] left for the next time the window is built.
    pub fn settle(&mut self) {
        let later = std::mem::take(self.later.get_mut().unwrap_or_else(PoisonError::into_inner));
        for (target, picture) in later {
            match picture {
                Some(picture) => self.keep(&target, picture),
                None => self.kept.retain(|(kept, _)| kept != &target),
            }
        }
    }

    fn keep(&mut self, target: &FrameTarget, picture: Picture) {
        match self.kept.iter_mut().find(|(kept, _)| kept == target) {
            Some((_, slot)) => {
                (slot.width, slot.height) = (picture.width, picture.height);
                slot.put(picture);
            }
            None => self.kept.push((target.clone(), TrackPicture::new(picture))),
        }
    }

    /// Put `picture` in the tiles of `target` when it has any and they fit it; or else leave
    /// it for [`Self::settle`], and say so.
    fn keep_in_place(&self, target: &FrameTarget, picture: Picture) -> bool {
        let mut later = lock(&self.later);
        // One that waits is older, and must not come after this one.
        let waits = later.iter().any(|(waiting, _)| waiting == target);
        let size = (picture.width, picture.height);
        let slot = self
            .picture(target)
            .filter(|slot| !waits && (slot.width, slot.height) == size);
        if let Some(slot) = slot {
            drop(later);
            slot.put(picture);
            return true;
        }
        later.push((target.clone(), Some(picture)));
        false
    }

    fn arrived(&self, target: &FrameTarget) -> u64 {
        self.sights.arrived(target, Instant::now());
        self.generation
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1)
    }

    /// `picture` as it is kept; `None` for a format no tile draws.
    fn read(&self, target: &FrameTarget, picture: CpuPicture) -> Option<Picture> {
        let format = match picture.format() {
            PixelFormat::I420 => PictureFormat::I420,
            PixelFormat::Rgba => PictureFormat::Rgba,
            other @ PixelFormat::Nv12 => {
                tracing::warn!(track = ?target.track, format = ?other, "the call area does not draw this picture format");
                return None;
            }
        };
        Some(Picture {
            format,
            width: picture.width(),
            height: picture.height(),
            generation: self.arrived(target),
            pixels: Some(picture),
        })
    }

    /// `frame` converted into the slot's texture for `target`, and the picture that marks it.
    fn import(&self, target: &FrameTarget, frame: GpuFrame) -> Result<Picture, GpuRefusal> {
        let (width, height) = self.gpu.show(target, frame)?;
        Ok(Picture {
            format: PictureFormat::Gpu,
            width,
            height,
            generation: self.arrived(target),
            pixels: None,
        })
    }

    fn ended(&self, target: &FrameTarget) {
        self.gpu.clear(target);
        self.sights.forget(target);
    }
}

impl FrameSink for VideoFrames {
    type Gpu = ();

    fn show_picture(&mut self, target: &FrameTarget, picture: CpuPicture) {
        self.settle();
        if let Some(picture) = self.read(target, picture) {
            self.keep(target, picture);
        }
    }

    fn show_gpu_frame(&mut self, target: &FrameTarget, frame: GpuFrame) -> GpuImport {
        self.settle();
        match self.import(target, frame) {
            Ok(picture) => {
                self.keep(target, picture);
                GpuImport::Imported
            }
            Err(reason) => GpuImport::Refused(reason),
        }
    }

    fn clear(&mut self, target: &FrameTarget) {
        self.settle();
        self.kept.retain(|(kept, _)| kept != target);
        self.ended(target);
    }
}

/// Shows pictures in tiles that are built already, without building the window again. A picture
/// with no tile, or one of another size, waits for [`VideoFrames::settle`].
#[derive(Debug)]
pub struct InPlace<'a> {
    frames: &'a VideoFrames,
    /// Something was left for `settle`, so the window is to be built again.
    pub left_over: bool,
}

impl FrameSink for InPlace<'_> {
    type Gpu = ();

    fn show_picture(&mut self, target: &FrameTarget, picture: CpuPicture) {
        if let Some(picture) = self.frames.read(target, picture) {
            self.left_over |= !self.frames.keep_in_place(target, picture);
        }
    }

    fn show_gpu_frame(&mut self, target: &FrameTarget, frame: GpuFrame) -> GpuImport {
        match self.frames.import(target, frame) {
            Ok(picture) => {
                self.left_over |= !self.frames.keep_in_place(target, picture);
                GpuImport::Imported
            }
            Err(reason) => GpuImport::Refused(reason),
        }
    }

    fn clear(&mut self, target: &FrameTarget) {
        lock(&self.frames.later).push((target.clone(), None));
        self.frames.ended(target);
        self.left_over = true;
    }
}
