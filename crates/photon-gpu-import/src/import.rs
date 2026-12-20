//! A decoded NV12 picture brought into the GUI's wgpu device as a DMA-BUF, with no CPU copy.
//!
//! Each plane is imported as its own texture through wgpu-hal's Vulkan external memory: luma
//! as `R8Unorm`, interleaved chroma as `Rg8Unorm` at half size. One render pass converts
//! them into an RGBA texture the GUI owns, and the import waits for that pass before
//! returning, because the core lends the buffer for one call only.
//!
//! This is the GUI's only `unsafe` (spec 016 T051). Everything the two hal calls rely on
//! is checked first in safe code: the device, the format, the size, and that each plane
//! fits the buffer it names ([`check_plane`]).

#![allow(unsafe_code)]

use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::os::fd::{BorrowedFd, OwnedFd};
use std::time::Duration;

use photon_api::frames::{GpuFrame, GpuRefusal};

/// DRM fourcc `NV12`: a luma plane, then one plane of interleaved Cb/Cr at half size.
pub const NV12: u32 = u32::from_le_bytes(*b"NV12");

/// The format of the texture [`GpuImporter::import`] draws into.
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// How long an import waits for its conversion. A frame takes well under a millisecond; a
/// GPU that needs this long is hung, and the call falls back to CPU pictures.
const CONVERT_TIMEOUT: Duration = Duration::from_secs(1);

/// One plane of a DMA-BUF.
#[derive(Debug, Clone, Copy)]
pub struct Plane<'a> {
    pub fd: BorrowedFd<'a>,
    pub offset: u32,
    pub stride: u32,
}

/// An NV12 picture in two DMA-BUF planes. `width` and `height` are the visible picture; the
/// buffer may be taller (decoders pad to whole macroblocks).
#[derive(Debug, Clone, Copy)]
pub struct Nv12<'a> {
    pub modifier: u64,
    pub width: u32,
    pub height: u32,
    pub luma: Plane<'a>,
    pub chroma: Plane<'a>,
}

impl<'a> Nv12<'a> {
    /// The two planes of a frame the core lent.
    ///
    /// # Errors
    ///
    /// [`ImportError::Format`] unless the frame is NV12 in exactly two planes.
    pub fn from_frame(frame: &'a GpuFrame) -> Result<Self, ImportError> {
        let format = ImportError::Format {
            fourcc: frame.fourcc(),
            planes: frame.plane_count(),
        };
        if frame.fourcc() != NV12 || frame.plane_count() != 2 {
            return Err(format);
        }
        let mut planes = frame.planes().map(|p| Plane {
            fd: p.fd,
            offset: p.offset,
            stride: p.stride,
        });
        let (Some(luma), Some(chroma)) = (planes.next(), planes.next()) else {
            return Err(format);
        };
        Ok(Self {
            modifier: frame.modifier(),
            width: frame.width(),
            height: frame.height(),
            luma,
            chroma,
        })
    }

    /// Width and height of the chroma plane, in Cb/Cr pairs.
    const fn chroma_size(&self) -> (u32, u32) {
        (self.width.div_ceil(2), self.height.div_ceil(2))
    }
}

/// Which plane an error is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaneName {
    Luma,
    Chroma,
}

impl std::fmt::Display for PlaneName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Luma => "luma",
            Self::Chroma => "chroma",
        })
    }
}

/// Why a plane does not fit its buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LayoutError {
    #[error("stride {stride} is shorter than a row of {row} bytes")]
    StrideTooShort { stride: u32, row: u64 },
    #[error("the plane ends at byte {end}, past the buffer's {len}")]
    PastEnd { end: u64, len: u64 },
    #[error("the plane has no rows")]
    NoRows,
}

/// Check that `rows` rows of `row` bytes, `stride` apart from `offset`, lie inside a buffer of
/// `len` bytes. The last row needs only `row` bytes, not a whole stride.
///
/// # Errors
///
/// The first way the plane does not fit.
pub fn check_plane(
    offset: u32,
    stride: u32,
    row: u64,
    rows: u32,
    len: u64,
) -> Result<(), LayoutError> {
    if u64::from(stride) < row {
        return Err(LayoutError::StrideTooShort { stride, row });
    }
    let before_last = rows.checked_sub(1).ok_or(LayoutError::NoRows)?;
    // u32 * u32 + u32 + u64 cannot overflow u64 for any row a u32-wide picture has, but the
    // checks keep that from being something to argue about.
    let end = u64::from(stride)
        .checked_mul(u64::from(before_last))
        .and_then(|bytes| bytes.checked_add(u64::from(offset)))
        .and_then(|bytes| bytes.checked_add(row))
        .unwrap_or(u64::MAX);
    if end > len {
        return Err(LayoutError::PastEnd { end, len });
    }
    Ok(())
}

/// Why a GPU frame was not imported.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("the GPU device was created without DMA-BUF import (VULKAN_EXTERNAL_MEMORY_DMA_BUF)")]
    NoExternalMemory,
    #[error("the GPU device is not a Vulkan device")]
    NotVulkan,
    #[error("fourcc {fourcc:#010x} in {planes} planes is not two-plane NV12")]
    Format { fourcc: u32, planes: usize },
    #[error("a {width}x{height} picture is empty or wider than the device's {max} texels")]
    Size { width: u32, height: u32, max: u32 },
    #[error("cannot measure the {plane} plane's buffer")]
    BufferSize {
        plane: PlaneName,
        #[source]
        source: std::io::Error,
    },
    #[error("the {plane} plane does not fit its buffer")]
    Layout {
        plane: PlaneName,
        #[source]
        source: LayoutError,
    },
    #[error("the driver would not import the {plane} plane with modifier {modifier:#018x}")]
    Import {
        plane: PlaneName,
        modifier: u64,
        #[source]
        source: wgpu::hal::DeviceError,
    },
    #[error(
        "the target is a {got_width}x{got_height} {got_format:?} texture; the picture needs \
         {width}x{height} {TARGET_FORMAT:?} with RENDER_ATTACHMENT"
    )]
    Target {
        got_width: u32,
        got_height: u32,
        got_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    },
    #[error("waiting for the conversion failed")]
    Wait(#[source] wgpu::PollError),
}

impl ImportError {
    /// The reason the core is told; it counts it and sends CPU pictures for the track.
    #[must_use]
    pub const fn refusal(&self) -> GpuRefusal {
        match self {
            Self::NoExternalMemory => GpuRefusal::NoExternalMemory,
            Self::NotVulkan => GpuRefusal::NotOnThisPlatform,
            Self::Format { .. } => GpuRefusal::UnsupportedFormat,
            Self::Size { .. }
            | Self::BufferSize { .. }
            | Self::Layout { .. }
            | Self::Target { .. } => GpuRefusal::BadLayout,
            Self::Import { .. } => GpuRefusal::UnsupportedModifier,
            Self::Wait(_) => GpuRefusal::GpuTimeout,
        }
    }
}

/// The conversion pipeline, built once per device.
#[derive(Debug)]
pub struct GpuImporter {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl GpuImporter {
    #[must_use]
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("import.wgsl"));
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gpu_import planes"),
            entries: &[texture(0), texture(1)],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gpu_import"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gpu_import nv12 to rgba"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TARGET_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, layout }
    }

    /// Import `picture` and draw it into `target`, which must be `width` x `height`
    /// [`TARGET_FORMAT`] with `RENDER_ATTACHMENT`. Returns once the GPU has finished, so the
    /// buffer can go back to the decoder.
    ///
    /// # Errors
    ///
    /// Every [`ImportError`]; [`ImportError::refusal`] gives the reason for the core.
    #[tracing::instrument(
        name = "gpu_import",
        skip_all,
        fields(width = picture.width, height = picture.height, modifier = picture.modifier),
    )]
    pub fn import(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        picture: &Nv12<'_>,
        target: &wgpu::Texture,
    ) -> Result<(), ImportError> {
        if !device
            .features()
            .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF)
        {
            return Err(ImportError::NoExternalMemory);
        }
        let max = device.limits().max_texture_dimension_2d;
        let (width, height) = (picture.width, picture.height);
        if width == 0 || height == 0 || width > max || height > max {
            return Err(ImportError::Size { width, height, max });
        }
        let target_ok = target.width() == width
            && target.height() == height
            && target.format() == TARGET_FORMAT
            && target
                .usage()
                .contains(wgpu::TextureUsages::RENDER_ATTACHMENT);
        if !target_ok {
            return Err(ImportError::Target {
                got_width: target.width(),
                got_height: target.height(),
                got_format: target.format(),
                width,
                height,
            });
        }

        let (chroma_width, chroma_height) = picture.chroma_size();
        let luma = PlaneImport {
            name: PlaneName::Luma,
            plane: picture.luma,
            format: wgpu::TextureFormat::R8Unorm,
            width,
            height,
            row: u64::from(width),
        };
        let chroma = PlaneImport {
            name: PlaneName::Chroma,
            plane: picture.chroma,
            format: wgpu::TextureFormat::Rg8Unorm,
            width: chroma_width,
            height: chroma_height,
            row: u64::from(chroma_width).saturating_mul(2),
        };
        // Both planes are checked before either is imported, so a bad chroma plane does not
        // leave a luma import behind.
        let luma_fd = luma.checked_fd()?;
        let chroma_fd = chroma.checked_fd()?;
        let luma_texture = luma.import(device, picture.modifier, luma_fd)?;
        let chroma_texture = chroma.import(device, picture.modifier, chroma_fd)?;

        let view =
            |texture: &wgpu::Texture| texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (luma_view, chroma_view, target_view) =
            (view(&luma_texture), view(&chroma_texture), view(target));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gpu_import planes"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&luma_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&chroma_view),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gpu_import"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gpu_import nv12 to rgba"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        let submission = queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(CONVERT_TIMEOUT),
            })
            .map_err(ImportError::Wait)?;
        Ok(())
    }
}

/// One plane on its way in: what it is, and the texture it becomes.
struct PlaneImport<'a> {
    name: PlaneName,
    plane: Plane<'a>,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    /// Bytes of one row of texels.
    row: u64,
}

impl PlaneImport<'_> {
    /// A descriptor of our own for the plane's buffer, once the plane is known to fit it.
    fn checked_fd(&self) -> Result<OwnedFd, ImportError> {
        let size_error = |source| ImportError::BufferSize {
            plane: self.name,
            source,
        };
        let mut file = File::from(self.plane.fd.try_clone_to_owned().map_err(size_error)?);
        // A DMA-BUF's size is where seeking to its end lands.
        let len = file.seek(SeekFrom::End(0)).map_err(size_error)?;
        file.seek(SeekFrom::Start(0)).map_err(size_error)?;
        check_plane(
            self.plane.offset,
            self.plane.stride,
            self.row,
            self.height,
            len,
        )
        .map_err(|source| ImportError::Layout {
            plane: self.name,
            source,
        })?;
        Ok(OwnedFd::from(file))
    }

    fn import(
        &self,
        device: &wgpu::Device,
        modifier: u64,
        fd: OwnedFd,
    ) -> Result<wgpu::Texture, ImportError> {
        let size = wgpu::Extent3d {
            width: self.width,
            height: self.height,
            depth_or_array_layers: 1,
        };
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("gpu_import plane"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUses::RESOURCE,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: Vec::new(),
        };
        // SAFETY: `as_hal` hands back the device wgpu itself drives, borrowed for this block
        // only; nothing here destroys it or records commands on it.
        let hal_device =
            unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }.ok_or(ImportError::NotVulkan)?;
        // SAFETY: the device has VULKAN_EXTERNAL_MEMORY_DMA_BUF (checked by the caller). `fd`
        // is our own duplicate of a DMA-BUF descriptor, and `checked_fd` proved that `stride`
        // rows from `offset` fit inside that buffer for this texture's size and format. The
        // modifier is the one the exporter reported for this buffer. On success the driver
        // owns `fd`; on failure it is closed.
        let raw = unsafe {
            hal_device.texture_from_dmabuf_fd(
                fd,
                &hal_desc,
                modifier,
                u64::from(self.plane.stride),
                u64::from(self.plane.offset),
            )
        }
        .map_err(|source| ImportError::Import {
            plane: self.name,
            modifier,
            source,
        })?;
        drop(hal_device);
        let desc = wgpu::TextureDescriptor {
            label: Some("gpu_import plane"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        // SAFETY: `raw` was created on this device's Vulkan backend just above, with the same
        // size, format and usage as `desc`. The image is new, so its contents are in the
        // undefined layout, which is what UNINITIALIZED tells wgpu.
        Ok(unsafe {
            device.create_texture_from_hal::<wgpu::hal::api::Vulkan>(
                raw,
                &desc,
                wgpu::TextureUses::UNINITIALIZED,
            )
        })
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::panic,
    reason = "tests compare against a naive model over small numbers"
)]
mod tests {
    use super::*;

    #[test]
    fn a_plane_that_fits_exactly_is_accepted() {
        // 4 rows of 10 bytes at stride 16 from offset 8: the last row ends at 8 + 48 + 10.
        assert_eq!(check_plane(8, 16, 10, 4, 66), Ok(()));
    }

    #[test]
    fn a_plane_one_byte_past_the_end_is_refused() {
        assert_eq!(
            check_plane(8, 16, 10, 4, 65),
            Err(LayoutError::PastEnd { end: 66, len: 65 })
        );
    }

    #[test]
    fn a_stride_shorter_than_a_row_is_refused() {
        assert_eq!(
            check_plane(0, 9, 10, 1, 1_000),
            Err(LayoutError::StrideTooShort { stride: 9, row: 10 })
        );
    }

    #[test]
    fn a_plane_with_no_rows_is_refused() {
        assert_eq!(check_plane(0, 16, 10, 0, 1_000), Err(LayoutError::NoRows));
    }

    #[test]
    fn the_largest_plane_is_measured_without_wrapping() {
        // (2^32 - 1)^2 - (2^32 - 1) + 2 * (2^32 - 1) = 2^64 - 2^32: the furthest any plane
        // can reach, just inside u64.
        let end = u64::MAX - u64::from(u32::MAX);
        let max = |len| check_plane(u32::MAX, u32::MAX, u64::from(u32::MAX), u32::MAX, len);
        assert_eq!(max(end), Ok(()));
        assert_eq!(
            max(end - 1),
            Err(LayoutError::PastEnd { end, len: end - 1 })
        );
    }

    #[test]
    fn small_layouts_fit_exactly_when_every_row_lies_in_the_buffer() {
        for offset in 0..6u32 {
            for stride in 0..6u32 {
                for row in 0..6u64 {
                    for rows in 0..4u32 {
                        for len in 0..30u64 {
                            let fits = u64::from(stride) >= row
                                && rows > 0
                                && (0..u64::from(rows)).all(|r| {
                                    u64::from(offset) + r * u64::from(stride) + row <= len
                                });
                            assert_eq!(
                                check_plane(offset, stride, row, rows, len).is_ok(),
                                fits,
                                "offset {offset} stride {stride} row {row} rows {rows} len {len}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The values where u32 and u64 arithmetic wrap: zero, one, either side of some powers of
    /// two a field can reach, and the maxima.
    fn extremes(bits: u32) -> Vec<u64> {
        let max = if bits == 64 {
            u64::MAX
        } else {
            (1u64 << bits) - 1
        };
        let mut values = vec![0, 1, 2, max - 1, max];
        // Every fourth power keeps the product of five fields' worth of values small.
        for power in (1..bits).step_by(4) {
            let at = 1u64 << power;
            values.extend([at - 1, at, at + 1]);
        }
        values.retain(|value| *value <= max);
        values.sort_unstable();
        values.dedup();
        values
    }

    #[test]
    fn extreme_layouts_agree_with_wide_arithmetic() {
        // u128 holds every product and sum of these fields, so it is the model: the plane
        // fits when the stride covers the row, there is a row, and the last row ends inside.
        let u32s: Vec<u32> = extremes(32)
            .into_iter()
            .filter_map(|value| u32::try_from(value).ok())
            .collect();
        let u64s = extremes(64);
        let mut checked = 0u64;
        for &offset in &u32s {
            for &stride in &u32s {
                for &row in &u64s {
                    for &rows in &u32s {
                        let end = u128::from(stride) * u128::from(rows.saturating_sub(1))
                            + u128::from(offset)
                            + u128::from(row);
                        // Lengths on both sides of the true end, and the extremes.
                        let mut lens = vec![0, u64::MAX];
                        if let Ok(end) = u64::try_from(end) {
                            lens.extend([end.saturating_sub(1), end, end.saturating_add(1)]);
                        }
                        for len in lens {
                            let fits =
                                u64::from(stride) >= row && rows > 0 && end <= u128::from(len);
                            assert_eq!(
                                check_plane(offset, stride, row, rows, len).is_ok(),
                                fits,
                                "offset {offset} stride {stride} row {row} rows {rows} len {len}"
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 100_000, "only {checked} layouts were tried");
    }

    struct XorShift(u64);

    impl XorShift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        /// Half the time an edge of `bits` wide arithmetic, else any value that wide.
        fn value(&mut self, bits: u32, edges: &[u64]) -> u64 {
            let pick = self.next();
            let raw = if pick.is_multiple_of(2) {
                edges
                    .get(usize::try_from(pick / 2).unwrap_or(0) % edges.len())
                    .copied()
                    .unwrap_or(0)
            } else {
                self.next()
            };
            if bits == 64 {
                raw
            } else {
                raw & ((1u64 << bits) - 1)
            }
        }
    }

    /// The fuzz target for [`check_plane`]: random layouts from a fixed seed, mostly near the
    /// values where arithmetic wraps. Nothing may panic, and every answer matches u128.
    #[test]
    fn random_layouts_agree_with_wide_arithmetic() {
        let small = extremes(32);
        let wide = extremes(64);
        let narrow = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
        let mut random = XorShift(0x9e37_79b9_7f4a_7c15);
        let mut accepted = 0u32;
        for _ in 0..500_000 {
            let offset = narrow(random.value(32, &small));
            let stride = narrow(random.value(32, &small));
            let row = random.value(64, &wide);
            let rows = narrow(random.value(32, &small));
            let end = u128::from(stride) * u128::from(rows.saturating_sub(1))
                + u128::from(offset)
                + u128::from(row);
            // A length near the true end as often as a random one, or the fits are too rare.
            let len = if random.next().is_multiple_of(2) {
                u64::try_from(end)
                    .unwrap_or(u64::MAX)
                    .saturating_add(random.next() % 3)
                    .saturating_sub(1)
            } else {
                random.value(64, &wide)
            };
            let fits = u64::from(stride) >= row && rows > 0 && end <= u128::from(len);
            let ok = check_plane(offset, stride, row, rows, len).is_ok();
            assert_eq!(
                ok, fits,
                "offset {offset} stride {stride} row {row} rows {rows} len {len}"
            );
            accepted += u32::from(ok);
        }
        assert!(accepted > 1_000, "only {accepted} layouts fit");
    }

    #[test]
    fn odd_pictures_round_chroma_up() {
        let file = std::fs::File::open("/dev/null").unwrap_or_else(|e| panic!("{e}"));
        let fd = std::os::fd::AsFd::as_fd(&file);
        let plane = Plane {
            fd,
            offset: 0,
            stride: 0,
        };
        let picture = Nv12 {
            modifier: 0,
            width: 641,
            height: 359,
            luma: plane,
            chroma: plane,
        };
        assert_eq!(picture.chroma_size(), (321, 180));
    }

    #[test]
    fn every_error_maps_to_a_refusal_the_core_knows() {
        assert_eq!(
            ImportError::NoExternalMemory.refusal(),
            GpuRefusal::NoExternalMemory
        );
        assert_eq!(
            ImportError::NotVulkan.refusal(),
            GpuRefusal::NotOnThisPlatform
        );
        assert_eq!(
            ImportError::Format {
                fourcc: 0,
                planes: 3
            }
            .refusal(),
            GpuRefusal::UnsupportedFormat
        );
        assert_eq!(
            ImportError::Wait(wgpu::PollError::Timeout).refusal(),
            GpuRefusal::GpuTimeout
        );
    }
}
