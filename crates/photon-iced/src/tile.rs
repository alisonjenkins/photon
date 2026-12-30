//! A video tile: draws a track's newest [`Picture`] with wgpu through iced's shader widget.
//!
//! Each picture is uploaded once, when its generation changes, into textures kept per track.
//! I420 is uploaded as its three planes and converted in the shader, so the CPU never converts
//! colour. A GPU picture is not uploaded at all: it is drawn from the texture the
//! [`GpuSlot`] converted the decoder's DMA-BUF into. Tracks not drawn in a frame lose their
//! textures when iced trims the pipeline.
//!
//! [`GpuConnector`] is the other half of the GPU path: iced shows its device only inside a
//! shader widget, so a one-pixel widget in the call area hands it to the slot.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use iced::time::{Duration, Instant};
use iced::widget::shader::{self, Action, Pipeline, Primitive, Viewport};
use iced::{Event, Rectangle, Size, mouse, wgpu};
use photon_api::frames::FrameTarget;
use photon_api::frames::Plane;
use photon_api::share_zoom::Point;
use photon_api::share_zoom::View;

use crate::gpu::GpuSlot;
use crate::video::{Picture, PictureFormat, TrackPicture};
use crate::visibility::TileSights;

/// The tile's WGSL source.
pub const SHADER: &str = include_str!("tile.wgsl");

/// Four vertices: the picture's quad as a triangle strip.
const QUAD_VERTICES: u32 = 4;
/// `Tile` in tile.wgsl: `scale: vec2<f32>`, `mode: u32`, `srgb_target: u32`, `view: vec4<f32>`.
const UNIFORM_BYTES: u64 = 48;
/// How long a track's textures outlive its last draw. Every window shares them and each one
/// trims after it draws, so without this a tile in one window would lose its textures, and
/// upload its picture afresh, whenever another window drew.
const KEPT_UNDRAWN: Duration = Duration::from_secs(1);
const MODE_RGBA: u32 = 0;
const MODE_I420: u32 = 1;
const MODE_GPU: u32 = 2;

/// The picture's size inside a tile of `bounds`, from 0 to 1 on each side, keeping its aspect
/// ratio. Nothing is drawn for an empty picture or tile.
#[must_use]
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a ratio between 0 and 1 fits f32"
)]
pub fn fit(width: u32, height: u32, bounds: Size) -> [f32; 2] {
    if width == 0 || height == 0 || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return [0.0, 0.0];
    }
    let picture = f64::from(width) / f64::from(height);
    let tile = f64::from(bounds.width) / f64::from(bounds.height);
    if picture > tile {
        [1.0, (tile / picture) as f32]
    } else {
        [(picture / tile) as f32, 1.0]
    }
}

/// The least of a camera's picture that must stay for it to be cut to its tile's shape. A
/// portrait picture in a wide tile keeps its bars rather than lose most of itself.
const LEAST_KEPT: f32 = 0.7;

/// The middle part of a picture that fills a tile of `bounds`, or `None` where too little of
/// the picture would be left.
#[must_use]
pub fn crop(width: u32, height: u32, bounds: Size) -> Option<View> {
    let [across, down] = fit(width, height, bounds);
    // The side that `fit` leaves bars along is the one that is whole.
    let (wide, high) = (down, across);
    if wide.min(high) < LEAST_KEPT {
        return None;
    }
    let ends = |kept: f32| (0.5 - kept / 2.0, 0.5 + kept / 2.0);
    let ((left, right), (top, bottom)) = (ends(wide), ends(high));
    Some(View {
        min: Point::new(left, top),
        max: Point::new(right, bottom),
    })
}

/// `part` of what `view` shows, which may be mirrored.
fn within(view: View, part: View) -> View {
    let size = view.size();
    let at = |x: f32, y: f32| Point::new(size.x.mul_add(x, view.min.x), size.y.mul_add(y, view.min.y));
    View {
        min: at(part.min.x, part.min.y),
        max: at(part.max.x, part.max.y),
    }
}

/// The physical pixels a picture fills: `scale` (from [`fit`]) of a tile of `bounds` logical
/// pixels, on a display of `scale_factor`.
#[must_use]
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a float to integer cast saturates, and a tile's side is small and positive"
)]
pub fn drawn_size(scale: [f32; 2], bounds: Size, scale_factor: f32) -> (u32, u32) {
    let side = |scale: f32, side: f32| (scale * side * scale_factor).round() as u32;
    let [x, y] = scale;
    (side(x, bounds.width), side(y, bounds.height))
}

/// The shader widget's program for one track's tile.
#[derive(Debug)]
pub struct VideoTile {
    target: FrameTarget,
    picture: TrackPicture,
    gpu: GpuSlot,
    mirrored: bool,
    corners: Option<f32>,
    sights: Option<TileSights>,
    aside: bool,
}

impl VideoTile {
    /// `gpu` is the slot a [`PictureFormat::Gpu`] picture's texture is kept in.
    #[must_use]
    pub const fn new(target: FrameTarget, picture: TrackPicture, gpu: GpuSlot) -> Self {
        Self {
            target,
            picture,
            gpu,
            mirrored: false,
            corners: None,
            sights: None,
            aside: false,
        }
    }

    /// Notes each draw in `sights`, so the camera of a tile that is not drawn can rest.
    #[must_use]
    pub fn seen_by(mut self, sights: &TileSights) -> Self {
        self.sights = Some(sights.clone());
        self
    }

    /// Drawn in the small call window, beside its place in the main one: see
    /// [`TileSights::drawn_aside`].
    #[must_use]
    pub const fn aside(mut self) -> Self {
        self.aside = true;
        self
    }

    /// Fills the tile, cutting off a little of the picture where it has another shape
    /// ([`crop`]), with round `corners` of this radius. For a camera; a shared screen is shown
    /// whole.
    #[must_use]
    pub const fn filling(mut self, corners: f32) -> Self {
        self.corners = Some(corners);
        self
    }

    /// Draws the picture flipped left to right when `mirrored`, as a camera preview of
    /// oneself is shown.
    #[must_use]
    pub const fn mirrored(mut self, mirrored: bool) -> Self {
        self.mirrored = mirrored;
        self
    }
}

/// The whole picture, flipped left to right: its left edge drawn on the tile's right.
pub const MIRRORED: View = View {
    min: Point::new(1.0, 0.0),
    max: Point::new(0.0, 1.0),
};

/// Which picture a tile drew last, by its generation; 0 before the first.
#[derive(Debug, Default)]
pub struct Drawn(Cell<u64>);

impl<Message> shader::Program<Message> for VideoTile {
    type State = Drawn;
    type Primitive = TilePrimitive;

    /// Ask for a frame when a newer picture has come than the one drawn last, so that nothing
    /// but the frame is needed to show it.
    fn update(
        &self,
        drawn: &mut Drawn,
        event: &Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let newer = || self.picture.newest().generation != drawn.0.get();
        (matches!(event, Event::Waken) && newer()).then(Action::request_redraw)
    }

    fn draw(&self, drawn: &Drawn, _: mouse::Cursor, _: Rectangle) -> TilePrimitive {
        let picture = self.picture.newest();
        drawn.0.set(picture.generation);
        let mut primitive = TilePrimitive::new(self.target.clone(), picture, self.gpu.clone());
        primitive.sights.clone_from(&self.sights);
        primitive.aside = self.aside;
        primitive.corners = self.corners;
        if self.mirrored {
            primitive.with_view(MIRRORED)
        } else {
            primitive
        }
    }
}

/// The one-pixel widget that gives the [`GpuSlot`] iced's device: see [`ConnectPrimitive`].
#[derive(Debug)]
pub struct GpuConnector {
    gpu: GpuSlot,
}

impl GpuConnector {
    #[must_use]
    pub const fn new(gpu: GpuSlot) -> Self {
        Self { gpu }
    }
}

impl<Message> shader::Program<Message> for GpuConnector {
    type State = ();
    type Primitive = ConnectPrimitive;

    fn draw(&self, (): &(), _: mouse::Cursor, _: Rectangle) -> ConnectPrimitive {
        ConnectPrimitive {
            gpu: self.gpu.clone(),
        }
    }
}

/// Draws nothing; its `prepare` connects iced's device to the slot, once.
#[derive(Debug)]
pub struct ConnectPrimitive {
    gpu: GpuSlot,
}

impl Primitive for ConnectPrimitive {
    type Pipeline = ConnectPipeline;

    fn prepare(
        &self,
        _: &mut ConnectPipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _: &Rectangle,
        _: &Viewport,
    ) {
        self.gpu.connect(device, queue);
    }

    fn draw(&self, _: &ConnectPipeline, _: &mut wgpu::RenderPass<'_>) -> bool {
        true
    }
}

/// [`ConnectPrimitive`] keeps nothing between frames.
#[derive(Debug)]
pub struct ConnectPipeline;

impl Pipeline for ConnectPipeline {
    fn new(_: &wgpu::Device, _: &wgpu::Queue, _: wgpu::TextureFormat) -> Self {
        Self
    }
}

/// One tile's draw for one frame.
#[derive(Debug)]
pub struct TilePrimitive {
    target: FrameTarget,
    picture: Arc<Picture>,
    gpu: GpuSlot,
    view: View,
    corners: Option<f32>,
    sights: Option<TileSights>,
    aside: bool,
}

impl TilePrimitive {
    /// `gpu` is the slot a [`PictureFormat::Gpu`] picture's texture is read from; a
    /// [`GpuSlot::default`] draws CPU pictures only.
    #[must_use]
    pub const fn new(target: FrameTarget, picture: Arc<Picture>, gpu: GpuSlot) -> Self {
        Self {
            target,
            picture,
            gpu,
            view: View::WHOLE,
            corners: None,
            sights: None,
            aside: false,
        }
    }

    /// Draws only `view`, a part of the picture from 0 to 1 across it, over the whole tile.
    #[must_use]
    pub const fn with_view(mut self, view: View) -> Self {
        self.view = view;
        self
    }
}

impl Primitive for TilePrimitive {
    type Pipeline = TilePipeline;

    fn prepare(
        &self,
        pipeline: &mut TilePipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let picture = &*self.picture;
        let scale = fit(picture.width, picture.height, bounds.size());
        let part = self.corners.and_then(|corners| {
            Some((crop(picture.width, picture.height, bounds.size())?, corners))
        });
        let (scale, view, corners) = part.map_or((scale, self.view, 0.0), |(part, corners)| {
            ([1.0, 1.0], within(self.view, part), corners)
        });
        if scale == [0.0, 0.0] {
            pipeline.tiles.remove(&self.target);
            return;
        }
        let pixels = viewport.scale_factor();
        let shape = [
            scale[0] * bounds.width * pixels,
            scale[1] * bounds.height * pixels,
            corners * pixels,
            0.0,
        ];
        if let Some(sights) = &self.sights {
            let (width, height) = drawn_size(scale, bounds.size(), viewport.scale_factor());
            if self.aside {
                sights.drawn_aside(&self.target, width, height);
            } else {
                sights.drawn(&self.target, width, height);
            }
        }
        // The converted texture the slot keeps; the next frame overwrites it in place.
        let gpu = match picture.format {
            PictureFormat::Gpu => {
                let Some(texture) = self.gpu.texture(&self.target) else {
                    // The track was cleared, or never imported here; nothing to draw.
                    pipeline.tiles.remove(&self.target);
                    return;
                };
                Some(texture)
            }
            PictureFormat::Rgba | PictureFormat::I420 => None,
        };
        let gpu = gpu.as_ref();
        let tile = match pipeline.tiles.entry(self.target.clone()) {
            std::collections::hash_map::Entry::Occupied(slot) => {
                let tile = slot.into_mut();
                if !tile.holds(picture, gpu) {
                    *tile =
                        Textures::new(device, &pipeline.layout, &pipeline.sampler, picture, gpu);
                }
                tile
            }
            std::collections::hash_map::Entry::Vacant(slot) => slot.insert(Textures::new(
                device,
                &pipeline.layout,
                &pipeline.sampler,
                picture,
                gpu,
            )),
        };
        if tile.generation != Some(picture.generation) {
            tile.upload(queue, picture);
        }
        tile.last_drawn = Instant::now();
        queue.write_buffer(
            &tile.uniform,
            0,
            &uniform(scale, view, picture.format, pipeline.srgb_target, shape),
        );
    }

    fn draw(&self, pipeline: &TilePipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let Some(tile) = pipeline.tiles.get(&self.target) else {
            return true;
        };
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &tile.bind_group, &[]);
        pass.draw(0..QUAD_VERTICES, 0..1);
        true
    }
}

fn uniform(
    scale: [f32; 2],
    view: View,
    format: PictureFormat,
    srgb_target: bool,
    shape: [f32; 4],
) -> [u8; 48] {
    let mode = match format {
        PictureFormat::Rgba => MODE_RGBA,
        PictureFormat::I420 => MODE_I420,
        PictureFormat::Gpu => MODE_GPU,
    };
    let size = view.size();
    let mut bytes = [0; 48];
    let words = [
        scale[0].to_le_bytes(),
        scale[1].to_le_bytes(),
        mode.to_le_bytes(),
        u32::from(srgb_target).to_le_bytes(),
        view.min.x.to_le_bytes(),
        view.min.y.to_le_bytes(),
        size.x.to_le_bytes(),
        size.y.to_le_bytes(),
    ];
    let shape = shape.map(f32::to_le_bytes);
    for (slot, word) in bytes
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(words.into_iter().chain(shape))
    {
        slot.copy_from_slice(&word);
    }
    bytes
}

/// The tile shader and every drawn track's textures.
pub struct TilePipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    srgb_target: bool,
    tiles: HashMap<FrameTarget, Textures>,
}

impl Pipeline for TilePipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let _span = tracing::debug_span!("tile_pipeline_new", ?format).entered();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("photon video tile"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let plane = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("photon video tile"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES),
                    },
                    count: None,
                },
                plane(1),
                plane(2),
                plane(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("photon video tile"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("photon video tile"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // The corners of a camera's tile let what is behind through.
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("photon video tile"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        Self {
            pipeline,
            layout,
            sampler,
            srgb_target: format.is_srgb(),
            tiles: HashMap::new(),
        }
    }

    fn trim(&mut self) {
        let now = Instant::now();
        self.tiles
            .retain(|_, tile| now.saturating_duration_since(tile.last_drawn) < KEPT_UNDRAWN);
    }
}

/// One track's textures, sized for its picture's format and size.
struct Textures {
    format: PictureFormat,
    width: u32,
    height: u32,
    planes: Vec<wgpu::Texture>,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    generation: Option<u64>,
    last_drawn: Instant,
}

impl Textures {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        picture: &Picture,
        gpu: Option<&wgpu::Texture>,
    ) -> Self {
        tracing::debug!(
            format = ?picture.format,
            width = picture.width,
            height = picture.height,
            "creating video tile textures"
        );
        let texture = |size: (u32, u32), format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("photon video tile plane"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let full = (picture.width, picture.height);
        let planes = match picture.format {
            // The slot's texture is the picture; the other two bindings need something valid.
            PictureFormat::Gpu => vec![
                gpu.cloned()
                    .unwrap_or_else(|| texture(full, wgpu::TextureFormat::Rgba8UnormSrgb)),
                texture((1, 1), wgpu::TextureFormat::R8Unorm),
                texture((1, 1), wgpu::TextureFormat::R8Unorm),
            ],
            PictureFormat::Rgba => vec![
                texture(full, wgpu::TextureFormat::Rgba8Unorm),
                texture((1, 1), wgpu::TextureFormat::R8Unorm),
                texture((1, 1), wgpu::TextureFormat::R8Unorm),
            ],
            PictureFormat::I420 => {
                let half = (picture.width.div_ceil(2), picture.height.div_ceil(2));
                vec![
                    texture(full, wgpu::TextureFormat::R8Unorm),
                    texture(half, wgpu::TextureFormat::R8Unorm),
                    texture(half, wgpu::TextureFormat::R8Unorm),
                ]
            }
        };
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("photon video tile"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let views: Vec<_> = planes
            .iter()
            .map(|plane| plane.create_view(&wgpu::TextureViewDescriptor::default()))
            .collect();
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        entries.extend(
            (1..)
                .zip(&views)
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                }),
        );
        entries.push(wgpu::BindGroupEntry {
            binding: 4,
            resource: wgpu::BindingResource::Sampler(sampler),
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("photon video tile"),
            layout,
            entries: &entries,
        });
        Self {
            format: picture.format,
            width: picture.width,
            height: picture.height,
            planes,
            uniform,
            bind_group,
            generation: None,
            last_drawn: Instant::now(),
        }
    }

    /// Whether these textures still fit `picture`, and for a GPU picture are still `gpu`'s.
    fn holds(&self, picture: &Picture, gpu: Option<&wgpu::Texture>) -> bool {
        self.format == picture.format
            && self.width == picture.width
            && self.height == picture.height
            && gpu.is_none_or(|texture| self.planes.first() == Some(texture))
    }

    fn upload(&mut self, queue: &wgpu::Queue, picture: &Picture) {
        let bytes_per_texel = match picture.format {
            PictureFormat::Rgba => 4,
            PictureFormat::I420 => 1,
            PictureFormat::Gpu => {
                // The slot already converted into the texture; there is nothing to copy.
                self.generation = Some(picture.generation);
                return;
            }
        };
        let Some(planes) = picture.planes() else {
            return;
        };
        for (texture, plane) in self.planes.iter().zip(planes.iter()) {
            let size = texture.size();
            let row = size.width.saturating_mul(bytes_per_texel);
            let Some(stride) = upload_stride(plane, row, size.height) else {
                tracing::warn!(
                    len = plane.data.len(),
                    stride = plane.stride,
                    width = size.width,
                    height = size.height,
                    "video picture plane is shorter than its texture; not drawn"
                );
                return;
            };
            // The rows keep the decoder's padding: wgpu steps over it.
            queue.write_texture(
                texture.as_image_copy(),
                plane.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(size.height),
                },
                size,
            );
        }
        self.generation = Some(picture.generation);
    }
}

/// The distance between `plane`'s rows, if it holds `rows` rows of `row` bytes at that
/// distance. The last row need not be padded.
fn upload_stride(plane: &Plane<'_>, row: u32, rows: u32) -> Option<u32> {
    let stride = u32::try_from(plane.stride).ok()?;
    if stride < row {
        return None;
    }
    let needed = u64::from(stride)
        .checked_mul(u64::from(rows.saturating_sub(1)))?
        .checked_add(u64::from(row))?;
    (u64::try_from(plane.data.len()).ok()? >= needed).then_some(stride)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plane_is_uploaded_at_its_own_stride_only_when_every_row_is_there() {
        let data = [0; 14];
        let stride_of = |len, stride| {
            data.get(..len)
                .and_then(|data| upload_stride(&Plane { data, stride }, 6, 2))
        };
        assert_eq!(stride_of(14, 8), Some(8), "the last row has no padding");
        assert_eq!(stride_of(13, 8), None, "the last row is a byte short");
        assert_eq!(stride_of(12, 6), Some(6), "no padding at all");
        assert_eq!(stride_of(14, 5), None, "rows closer than they are long");
    }

    /// The view's left, top, width and height as the shader reads them.
    fn view_words(bytes: &[u8; 48]) -> Vec<f32> {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .skip(4)
            .take(4)
            .map(|word| f32::from_le_bytes(*word))
            .collect()
    }

    #[test]
    fn a_camera_fills_its_tile_unless_most_of_it_would_be_cut_off() {
        let wide = Size::new(320.0, 180.0);
        let close = |view: Option<View>, sides: [f32; 4]| {
            let is = view.map(|view| [view.min.x, view.min.y, view.max.x, view.max.y]);
            is.is_some_and(|is| is.iter().zip(sides).all(|(a, b)| (a - b).abs() < 0.001))
        };
        assert!(close(crop(1280, 720, wide), [0.0, 0.0, 1.0, 1.0]));
        // A quarter of a 4:3 picture's height goes, half above and half below.
        assert!(close(crop(640, 480, wide), [0.0, 0.125, 1.0, 0.875]));
        assert!(close(crop(1280, 720, Size::new(240.0, 180.0)), [0.125, 0.0, 0.875, 1.0]));
        assert_eq!(crop(720, 1280, wide), None, "a phone held upright");
        assert_eq!(crop(0, 720, wide), None);
        let mirrored = crop(1280, 720, Size::new(240.0, 180.0)).map(|part| within(MIRRORED, part));
        assert!(close(mirrored, [0.875, 0.0, 0.125, 1.0]));
    }

    #[test]
    fn a_mirrored_tile_samples_from_the_right_edge_leftwards() {
        let mirrored = uniform([1.0, 1.0], MIRRORED, PictureFormat::Rgba, false, [0.0; 4]);
        // The view's left is the picture's right edge, and its width runs backwards.
        assert_eq!(view_words(&mirrored), [1.0, 0.0, -1.0, 1.0]);
        let whole = uniform([1.0, 1.0], View::WHOLE, PictureFormat::Rgba, false, [0.0; 4]);
        assert_eq!(view_words(&whole), [0.0, 0.0, 1.0, 1.0]);
    }
}
