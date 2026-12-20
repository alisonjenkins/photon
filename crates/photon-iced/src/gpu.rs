//! Where the call's GPU frames meet iced's wgpu device (spec 017 T071).
//!
//! iced hands out its `wgpu::Device` and `Queue` only inside a shader widget's `prepare`
//! ([`crate::tile`]), while the core lends frames to [`crate::video::VideoFrames`]. A
//! [`GpuSlot`] is the meeting point both hold: the first `prepare` connects the device to it,
//! and from then on the slot imports each lent DMA-BUF on that device
//! (`photon_gpu_import`), keeps the converted RGBA texture per track, and lets the tile
//! shader draw the texture.
//!
//! Until a `prepare` has run the slot has no device, and it refuses GPU frames. A refusal is
//! for good for the track (the core then sends pictures), so the call area always draws a
//! one-pixel [`crate::tile::GpuConnector`], which connects the device on the first frame iced
//! renders, long before a call's first video frame arrives.
//!
//! Off Linux nothing can import a DMA-BUF; the slot always refuses.

pub use imp::GpuSlot;

#[cfg(target_os = "linux")]
mod imp {
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use iced::wgpu;
    use photon_api::frames::{FrameTarget, GpuFrame, GpuRefusal};
    use photon_gpu_import::{GpuPicture, GpuTiles, PciIds, decoder_gpu, gpu_refusal};

    /// The shared GPU state of the call's video; cheap to clone, every clone is the same slot.
    #[derive(Debug, Clone, Default)]
    pub struct GpuSlot(Arc<Mutex<State>>);

    #[derive(Debug, Default)]
    enum State {
        /// iced has not handed over its device yet.
        #[default]
        Unconnected,
        /// The device cannot take the decoder's buffers.
        Refuse(GpuRefusal),
        Ready(Box<Ready>),
    }

    #[derive(Debug)]
    struct Ready {
        tiles: GpuTiles,
        /// The newest converted picture per target; the texture is reused while its size holds.
        pictures: Vec<(FrameTarget, GpuPicture)>,
    }

    impl GpuSlot {
        fn state(&self) -> MutexGuard<'_, State> {
            // A panic while the lock was held leaves the state as consistent as it was
            // before that call began: every update is one assignment.
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }

        /// Decide, once, whether `device` can show GPU frames: it must be the GPU the decoder
        /// lends from, with DMA-BUF import. Later calls do nothing.
        pub fn connect(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
            let mut state = self.state();
            if !matches!(*state, State::Unconnected) {
                return;
            }
            let adapter = device.adapter_info();
            let renderer = PciIds {
                vendor: adapter.vendor,
                device: adapter.device,
            };
            let decoder = decoder_gpu();
            let refusal = gpu_refusal(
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
            *state = refusal.map_or_else(
                || {
                    State::Ready(Box::new(Ready {
                        tiles: GpuTiles::new(device.clone(), queue.clone()),
                        pictures: Vec::new(),
                    }))
                },
                State::Refuse,
            );
        }

        /// Whether a device has been connected, whatever was decided about it.
        #[must_use]
        pub fn is_connected(&self) -> bool {
            !matches!(*self.state(), State::Unconnected)
        }

        /// Import and convert `frame` for `target`, wait for the GPU, and drop the frame, which
        /// hands the decoder its surface back. The size of the picture, on success.
        ///
        /// # Errors
        ///
        /// The reason the core is told, and from then on sends the track as pictures.
        // The lock is held across the import on purpose: it is the one writer of the textures.
        #[allow(clippy::significant_drop_tightening)]
        pub fn show(
            &self,
            target: &FrameTarget,
            frame: GpuFrame,
        ) -> Result<(u32, u32), GpuRefusal> {
            let mut state = self.state();
            let ready = match &mut *state {
                // iced has not rendered a tile yet. The core would refuse the track for good,
                // and no honest reason fits better than "not built for this platform", the
                // one Bevy's sink gives before its renderer connects.
                State::Unconnected => {
                    tracing::debug!(
                        track = ?target.track,
                        fourcc = frame.fourcc(),
                        modifier = frame.modifier(),
                        "refused a GPU video frame: iced's device is not connected yet"
                    );
                    return Err(GpuRefusal::NotOnThisPlatform);
                }
                State::Refuse(reason) => return Err(*reason),
                State::Ready(ready) => ready,
            };
            match ready.tiles.show(target, &frame) {
                Ok(picture) => {
                    drop(frame);
                    let size = (picture.width, picture.height);
                    match ready.pictures.iter_mut().find(|(kept, _)| kept == target) {
                        Some((_, kept)) => *kept = picture,
                        None => ready.pictures.push((target.clone(), picture)),
                    }
                    Ok(size)
                }
                Err(error) => {
                    tracing::warn!(
                        track = ?target.track,
                        error = %error,
                        source = ?std::error::Error::source(&error),
                        "refused a GPU video frame"
                    );
                    Err(error.refusal())
                }
            }
        }

        /// The converted texture last shown for `target`.
        #[must_use]
        pub fn texture(&self, target: &FrameTarget) -> Option<wgpu::Texture> {
            match &*self.state() {
                State::Ready(ready) => ready
                    .pictures
                    .iter()
                    .find(|(kept, _)| kept == target)
                    .map(|(_, picture)| picture.texture.clone()),
                State::Unconnected | State::Refuse(_) => None,
            }
        }

        /// Forget `target`'s texture; its track ended.
        pub fn clear(&self, target: &FrameTarget) {
            if let State::Ready(ready) = &mut *self.state() {
                ready.tiles.clear(target);
                ready.pictures.retain(|(kept, _)| kept != target);
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use iced::wgpu;
    use photon_api::frames::{FrameTarget, GpuFrame, GpuRefusal};

    /// No GPU import off Linux: the slot refuses every frame.
    #[derive(Debug, Clone, Default)]
    pub struct GpuSlot(());

    impl GpuSlot {
        pub const fn connect(&self, _: &wgpu::Device, _: &wgpu::Queue) {}

        #[must_use]
        pub const fn is_connected(&self) -> bool {
            false
        }

        /// # Errors
        ///
        /// Always [`GpuRefusal::NotOnThisPlatform`].
        pub fn show(
            &self,
            target: &FrameTarget,
            frame: GpuFrame,
        ) -> Result<(u32, u32), GpuRefusal> {
            tracing::debug!(
                track = ?target.track,
                fourcc = frame.fourcc(),
                modifier = frame.modifier(),
                "refused a GPU video frame: DMA-BUF import is Linux only"
            );
            drop(frame);
            Err(GpuRefusal::NotOnThisPlatform)
        }

        #[must_use]
        pub const fn texture(&self, _: &FrameTarget) -> Option<wgpu::Texture> {
            None
        }

        pub const fn clear(&self, _: &FrameTarget) {}
    }
}
