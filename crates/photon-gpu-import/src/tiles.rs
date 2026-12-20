//! Tiles' GPU path (spec 016 T051): a lent DMA-BUF picture converted to RGBA on the GUI's
//! own wgpu device, into a texture each target keeps for itself.
//!
//! [`GpuTiles::show`] imports a [`GpuFrame`] with [`GpuImporter`] and waits for the
//! conversion, so the frame, and with it the decoder's surface, is handed back as soon as
//! the call returns. The GUI then draws or copies from the converted texture.

use photon_api::frames::{FrameTarget, GpuFrame, GpuRefusal};

use crate::import::{GpuImporter, ImportError, Nv12, TARGET_FORMAT};

/// A picture converted to [`TARGET_FORMAT`] for a tile, ready to copy into its image.
#[derive(Debug, Clone)]
pub struct GpuPicture {
    /// The target's own texture; the next picture for the target overwrites it.
    pub texture: wgpu::Texture,
    pub width: u32,
    pub height: u32,
}

/// A GPU's PCI vendor and device ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciIds {
    pub vendor: u32,
    pub device: u32,
}

/// The ids of the GPU the VAAPI decoder opens: the first DRM render node with both in
/// sysfs, the same order the decoder tries them. `None` without one.
#[must_use]
pub fn decoder_gpu() -> Option<PciIds> {
    elementium_codec::vaapi::display::RENDER_NODES
        .iter()
        .find_map(|node| {
            let name = node.rsplit('/').next()?;
            let read = |file| {
                let text =
                    std::fs::read_to_string(format!("/sys/class/drm/{name}/device/{file}")).ok()?;
                u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
            };
            Some(PciIds {
                vendor: read("vendor")?,
                device: read("device")?,
            })
        })
}

/// The GUI's device and one conversion texture per target showing GPU pictures.
#[derive(Debug)]
pub struct GpuTiles {
    device: wgpu::Device,
    queue: wgpu::Queue,
    importer: GpuImporter,
    textures: Vec<(FrameTarget, wgpu::Texture)>,
}

impl GpuTiles {
    #[must_use]
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let importer = GpuImporter::new(&device);
        Self {
            device,
            queue,
            importer,
            textures: Vec::new(),
        }
    }

    /// Convert `frame` into `target`'s texture, sized to the frame, and wait for it.
    ///
    /// # Errors
    ///
    /// [`ImportError`] when the frame is not NV12, does not fit the device, or the device
    /// will not import or convert it. Each is permanent for the track's stream.
    pub fn show(
        &mut self,
        target: &FrameTarget,
        frame: &GpuFrame,
    ) -> Result<GpuPicture, ImportError> {
        let picture = Nv12::from_frame(frame)?;
        let max = self.device.limits().max_texture_dimension_2d;
        let (width, height) = (picture.width, picture.height);
        if width == 0 || height == 0 || width > max || height > max {
            return Err(ImportError::Size { width, height, max });
        }
        let texture = self.texture_for(target, width, height);
        self.importer
            .import(&self.device, &self.queue, &picture, &texture)?;
        Ok(GpuPicture {
            texture,
            width,
            height,
        })
    }

    /// Forget `target`'s texture; its track ended.
    pub fn clear(&mut self, target: &FrameTarget) {
        self.textures.retain(|(kept, _)| kept != target);
    }

    fn texture_for(&mut self, target: &FrameTarget, width: u32, height: u32) -> wgpu::Texture {
        let fits = |texture: &wgpu::Texture| texture.width() == width && texture.height() == height;
        if let Some((_, texture)) = self.textures.iter().find(|(kept, _)| kept == target)
            && fits(texture)
        {
            return texture.clone();
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("call tile conversion"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            // COPY_SRC for Bevy, which copies into its tile image; TEXTURE_BINDING for iced,
            // which samples the texture in its tile shader.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        self.clear(target);
        self.textures.push((target.clone(), texture.clone()));
        texture
    }
}

/// Why GPU frames cannot be converted on the renderer's GPU, if they cannot: it must be the
/// GPU the decoder lends from, with DMA-BUF import.
#[must_use]
pub const fn gpu_refusal(
    renderer: PciIds,
    decoder: Option<PciIds>,
    imports_dma_buf: bool,
) -> Option<GpuRefusal> {
    match decoder {
        Some(decoder) if decoder.vendor == renderer.vendor && decoder.device == renderer.device => {
            if imports_dma_buf {
                None
            } else {
                Some(GpuRefusal::NoExternalMemory)
            }
        }
        _ => Some(GpuRefusal::NotOnThisPlatform),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_decoders_gpu_with_dma_buf_import_converts_frames() {
        let amd = PciIds {
            vendor: 0x1002,
            device: 0x744c,
        };
        let intel = PciIds {
            vendor: 0x8086,
            device: 0x56a0,
        };
        assert_eq!(gpu_refusal(amd, Some(amd), true), None);
        assert_eq!(
            gpu_refusal(amd, Some(amd), false),
            Some(GpuRefusal::NoExternalMemory)
        );
        assert_eq!(
            gpu_refusal(amd, Some(intel), true),
            Some(GpuRefusal::NotOnThisPlatform),
            "a buffer from another GPU would cross the bus, or not import at all"
        );
        assert_eq!(
            gpu_refusal(amd, None, true),
            Some(GpuRefusal::NotOnThisPlatform)
        );
        let other_amd = PciIds {
            vendor: 0x1002,
            device: 0x73bf,
        };
        assert_eq!(
            gpu_refusal(amd, Some(other_amd), true),
            Some(GpuRefusal::NotOnThisPlatform),
            "two cards from one vendor are still two GPUs"
        );
    }
}
