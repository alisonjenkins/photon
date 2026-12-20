//! A decoded NV12 picture brought into a GUI's wgpu device as a DMA-BUF, with no CPU copy.
//!
//! Both GUIs that show video on the GPU (Bevy and iced) import through this crate, so the
//! workspace has one `unsafe` module for it (spec 011, specs/011-zero-copy-frames). The
//! crate is empty off Linux: DMA-BUFs are a Linux kernel object.

#[cfg(target_os = "linux")]
pub mod import;
#[cfg(target_os = "linux")]
pub mod tiles;

#[cfg(target_os = "linux")]
pub use import::{
    GpuImporter, ImportError, LayoutError, NV12, Nv12, Plane, PlaneName, TARGET_FORMAT, check_plane,
};
#[cfg(target_os = "linux")]
pub use tiles::{GpuPicture, GpuTiles, PciIds, decoder_gpu, gpu_refusal};
