//! What Photon checks before it takes a picture the card's child lends it as DMA-BUFs.
//!
//! A child that was taken over can send any descriptor it has, with any description. What
//! gets through here is a graphics buffer that holds the rows it is said to hold. Its
//! contents may still change while they are shown, which is a wrong picture and no more: they
//! are only ever pixels to the GPU. The importer measures the buffer once more itself.

use std::os::fd::{AsRawFd as _, OwnedFd};

use photon_codec::vaapi::prime::{self, RawDescriptor, RawLayer, RawObject};
use photon_types::dmabuf::{DmaBufLayout, DmaBufLease, DmaBufPlane, LeaseKey, LeaseReturns};

use crate::link::LentError;
use crate::wire::LentPicture;

/// `DMA_BUF_MAGIC` in the kernel's `linux/magic.h`: the file system every DMA-BUF is on.
const DMA_BUF_MAGIC: u64 = 0x444d_4142;

/// Take `fds` as the picture described, to be handed back through `returns`.
pub(super) fn take(
    picture: &LentPicture,
    fds: Vec<OwnedFd>,
    returns: &LeaseReturns,
) -> Result<DmaBufLease, LentError> {
    let mut raw = RawDescriptor {
        fourcc: prime::NV12,
        width: picture.width,
        height: picture.height,
        num_objects: u32::try_from(fds.len()).unwrap_or(u32::MAX),
        num_layers: 1,
        ..RawDescriptor::default()
    };
    if !is_plain(picture.modifier) {
        return Err(LentError::Modifier(picture.modifier));
    }
    if fds.is_empty() || fds.len() > raw.objects.len() {
        return Err(LentError::Count(fds.len()));
    }
    for (fd, object) in fds.iter().zip(&mut raw.objects) {
        *object = RawObject {
            fd: fd.as_raw_fd(),
            size: size_of_buffer(fd)?,
            drm_format_modifier: picture.modifier,
        };
    }
    let mut layer = RawLayer {
        drm_format: prime::NV12,
        num_planes: 2,
        ..RawLayer::default()
    };
    let slots = layer
        .object_index
        .iter_mut()
        .zip(&mut layer.offset)
        .zip(&mut layer.pitch);
    for (plane, ((object, offset), pitch)) in picture.planes.iter().zip(slots) {
        (*object, *offset, *pitch) = (plane.object, plane.offset, plane.pitch);
    }
    if let Some(first) = raw.layers.first_mut() {
        *first = layer;
    }
    let layout = prime::validate(&raw, picture.width, picture.height).map_err(LentError::Layout)?;
    let planes = layout.planes.map(|plane| DmaBufPlane {
        object: plane.object,
        offset: plane.offset,
        pitch: plane.pitch,
    });
    let key = LeaseKey {
        generation: picture.generation.into(),
        surface: picture.surface,
    };
    let layout = DmaBufLayout {
        fourcc: layout.drm_format,
        modifier: layout.modifier,
        width: layout.width,
        height: layout.height,
    };
    returns
        .lend(key, layout, fds, &planes)
        .map_err(|_| LentError::Count(0))
}

/// The buffer's own size, not what the child says it is.
fn size_of_buffer(fd: &OwnedFd) -> Result<u32, LentError> {
    let kind = rustix::fs::fstatfs(fd).map_err(|_| LentError::NotABuffer)?;
    if u64::try_from(kind.f_type).ok() != Some(DMA_BUF_MAGIC) {
        return Err(LentError::NotABuffer);
    }
    let size =
        rustix::fs::seek(fd, rustix::fs::SeekFrom::End(0)).map_err(|_| LentError::NotABuffer)?;
    Ok(u32::try_from(size).unwrap_or(u32::MAX))
}

/// Whether the pixels are all there is to a buffer in this order: rows, or one of AMD's
/// tilings without anything else in the buffer that the GPU would follow and nothing here
/// checks.
///
/// Before GFX12 that rules out compression, whose data is a part of the buffer with an offset
/// of its own. From GFX12 on (RX 9000) the hardware keeps that data out of reach, a compressed
/// picture has no such part (`drm/amd/amdgpu/amdgpu_display.c` gives it no extra plane), and the
/// driver compresses every picture it decodes.
pub(super) const fn is_plain(modifier: u64) -> bool {
    const LINEAR: u64 = 0;
    const AMD: u64 = 2;
    /// Fields of an AMD modifier, from `drm_fourcc.h`.
    const VERSION: u64 = 0xff;
    const GFX12: u64 = 5;
    const TILING: u64 = 0x1f << 8;
    const COMPRESSED: u64 = 1 << 13;
    const BLOCK: u64 = 3 << 18;

    if modifier == LINEAR {
        return true;
    }
    if modifier >> 56 != AMD {
        return false;
    }
    if modifier & VERSION == GFX12 {
        let known = AMD << 56 | VERSION | TILING | COMPRESSED | BLOCK;
        return modifier & !known == 0;
    }
    modifier & VERSION < GFX12 && modifier & COMPRESSED == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_layouts_that_are_all_pixels_are_taken() {
        assert!(is_plain(0));
        // GFX9 64K_S and GFX12 256K_2D.
        assert!(is_plain(0x0200_0000_0000_0901));
        assert!(is_plain(0x0200_0000_0000_0405));
        // GFX12 64K_2D, compressed: what an RX 9070 decodes to.
        assert!(is_plain(0x0200_0000_0008_2305));
        // Compressed on GFX9, with its data in the buffer.
        assert!(!is_plain(0x0200_0000_0000_2901));
        // A field GFX12 does not use, and a version not known yet.
        assert!(!is_plain(0x0200_0000_0008_6305));
        assert!(!is_plain(0x0200_0000_0000_0306));
        // Another vendor's, and "invalid".
        assert!(!is_plain(0x0100_0000_0000_0001));
        assert!(!is_plain(0x00ff_ffff_ffff_ffff));
    }
}
