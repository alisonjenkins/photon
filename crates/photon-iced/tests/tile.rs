//! The video tile's renderer: its shader, how it fits a picture in the tile, and the colours
//! it draws on a real device.
//!
//! The device test needs a wgpu adapter. A software one (lavapipe) is enough; without any,
//! it says so and checks nothing.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used)]

use std::sync::{Arc, LazyLock};

use iced::advanced::renderer::Scale;
use iced::wgpu;
use iced::widget::shader::{self, Pipeline, Primitive, Program as _, Viewport};
use iced::{Event, Rectangle, Size, mouse};
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_api::ids::{DeviceId, UserId};
use photon_api::share_zoom::{Point, View};
use photon_core::call::frames::show;
use photon_iced::gpu::GpuSlot;
use photon_iced::tile::{Drawn, SHADER, TilePipeline, TilePrimitive, VideoTile, drawn_size, fit};
use photon_iced::video::{Picture, VideoFrames};
use photon_types::{I420Frame, VideoFrame, VideoPicture};

const SIDE: u32 = 8;
const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Bytes per row of the read-back buffer: wgpu copies rows at 256-byte steps.
const READ_ROW: u32 = 256;

#[test]
fn the_shader_is_valid_wgsl() {
    let module = wgpu::naga::front::wgsl::parse_str(SHADER).map_err(|e| e.emit_to_string(SHADER));
    assert!(module.is_ok(), "tile.wgsl does not parse: {module:?}");
    let module = module.expect("parsed above");
    let checked = wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::empty(),
    )
    .validate(&module);
    assert!(checked.is_ok(), "tile.wgsl is not valid: {checked:?}");
}

#[test]
fn a_picture_fills_a_tile_of_its_own_shape() {
    assert_fits(fit(1280, 720, Size::new(320.0, 180.0)), [1.0, 1.0]);
}

#[test]
fn a_wide_picture_is_letterboxed_and_a_tall_one_pillarboxed() {
    assert_fits(fit(200, 100, Size::new(100.0, 100.0)), [1.0, 0.5]);
    assert_fits(fit(100, 200, Size::new(100.0, 100.0)), [0.5, 1.0]);
}

#[test]
fn a_picture_is_measured_in_the_displays_own_pixels() {
    let bounds = Size::new(320.0, 320.0);
    assert_eq!(
        drawn_size(fit(1280, 720, bounds), bounds, 1.5),
        (480, 270),
        "without the letterbox bars, at the display's scale"
    );
}

#[test]
fn an_empty_picture_or_tile_draws_nothing() {
    assert_fits(fit(0, 720, Size::new(320.0, 180.0)), [0.0, 0.0]);
    assert_fits(fit(1280, 720, Size::new(0.0, 180.0)), [0.0, 0.0]);
}

#[test]
fn an_rgba_picture_is_drawn_in_its_own_colours() {
    let Some(gpu) = Gpu::shared() else { return };
    let pixel = [200, 40, 90, 255];
    let picture = rgba(2, pixel);

    let drawn = gpu.draw(&picture);

    assert_eq!(drawn, [200, 40, 90, 255], "centre pixel of an RGBA tile");
}

#[test]
fn an_i420_picture_is_converted_with_bt601_studio_range() {
    let Some(gpu) = Gpu::shared() else { return };
    let (luma, cb, cr) = (160u8, 100u8, 150u8);
    let frame = I420Frame::from_planes(2, 2, &[luma; 4], &[cb], &[cr], 0).expect("a valid frame");
    let picture = kept(&mut VideoFrames::default(), VideoPicture::I420(frame));

    let drawn = gpu.draw(&picture);

    let expected = bt601(luma, cb, cr);
    for (channel, (got, want)) in drawn.iter().zip(expected).enumerate() {
        assert!(
            got.abs_diff(want) <= 1,
            "channel {channel}: drew {drawn:?}, expected {expected:?}"
        );
    }
}

#[test]
fn a_tile_whose_picture_changes_size_draws_the_new_picture() {
    let Some(gpu) = Gpu::shared() else { return };
    let mut pipeline = TilePipeline::new(&gpu.device, &gpu.queue, TARGET_FORMAT);
    let mut frames = VideoFrames::default();
    let small = kept(&mut frames, pixels(2, [200, 40, 90, 255].repeat(4)));
    let large = kept(&mut frames, pixels(4, [30, 160, 220, 255].repeat(16)));

    assert_eq!(
        gpu.draw_with(&mut pipeline, &small, View::WHOLE),
        [200, 40, 90, 255]
    );
    assert_eq!(
        gpu.draw_with(&mut pipeline, &large, View::WHOLE),
        [30, 160, 220, 255],
        "the tile kept textures of the old size"
    );
}

/// A `side` x `side` RGBA picture of one colour.
fn rgba(side: u32, pixel: [u8; 4]) -> Arc<Picture> {
    let texels = usize::try_from(side.pow(2)).expect("small picture");
    kept(
        &mut VideoFrames::default(),
        pixels(side, pixel.repeat(texels)),
    )
}

/// A `side` x `side` RGBA picture as a decoder makes it.
const fn pixels(side: u32, data: Vec<u8>) -> VideoPicture {
    VideoPicture::Rgba(VideoFrame {
        width: side,
        height: side,
        data,
        timestamp_us: 0,
    })
}

/// `picture` as the call area keeps it for its tile, once the core has shown it.
fn kept(frames: &mut VideoFrames, picture: VideoPicture) -> Arc<Picture> {
    let camera = camera();
    show(frames, &camera, picture).expect("a valid picture");
    frames.picture(&camera).expect("the picture is kept").newest()
}

/// The decoder pads rows; the padding must reach neither the picture's edge nor the next row.
#[test]
fn a_padded_picture_is_drawn_without_its_padding() {
    let Some(gpu) = Gpu::shared() else { return };
    let (luma, cb, cr) = (160u8, 100u8, 150u8);
    // 4x4, luma rows padded to 7 bytes and chroma rows to 5, the padding far from any colour.
    let row = |value: u8, width: usize, stride: usize| {
        let mut row = vec![255; stride];
        row.iter_mut().take(width).for_each(|byte| *byte = value);
        row
    };
    let data = [
        row(luma, 4, 7).repeat(4),
        row(cb, 2, 5).repeat(2),
        row(cr, 2, 5).repeat(2),
    ]
    .concat();
    let frame = I420Frame::from_padded(4, 4, data, 7, 5, 0).expect("a valid padded frame");
    let picture = kept(&mut VideoFrames::default(), VideoPicture::I420(frame));

    let expected = bt601(luma, cb, cr);
    for (x, y) in [(0.0, 0.0), (0.75, 0.0), (0.0, 0.75), (0.75, 0.75)] {
        let part = View {
            min: Point::new(x, y),
            max: Point::new(x + 0.25, y + 0.25),
        };
        let drawn = gpu.draw_view(&picture, part);
        assert!(
            drawn
                .iter()
                .zip(expected)
                .all(|(got, want)| got.abs_diff(want) <= 1),
            "at {x}, {y}: drew {drawn:?}, expected {expected:?}"
        );
    }
}

#[test]
fn a_zoomed_tile_draws_only_the_part_of_the_picture_in_view() {
    let Some(gpu) = Gpu::shared() else { return };
    let corners = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [9, 99, 199, 255],
    ];
    let picture = kept(&mut VideoFrames::default(), pixels(2, corners.concat()));
    let bottom_right = View {
        min: Point::MIDDLE,
        max: Point::ONE,
    };

    let drawn = gpu.draw_view(&picture, bottom_right);

    assert_eq!(
        drawn,
        [9, 99, 199, 255],
        "centre of the bottom right quarter"
    );
}

fn assert_fits(got: [f32; 2], want: [f32; 2]) {
    let close = got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6);
    assert!(close, "fitted {got:?}, expected {want:?}");
}

fn bt601(y: u8, u: u8, v: u8) -> [u8; 4] {
    let (y, cb, cr) = (
        (f32::from(y) - 16.0) / 219.0,
        (f32::from(u) - 128.0) / 224.0,
        (f32::from(v) - 128.0) / 224.0,
    );
    let to_byte = |c: f32| {
        let scaled = (c.clamp(0.0, 1.0) * 255.0).round();
        (0u8..=255)
            .find(|b| (f32::from(*b) - scaled).abs() < 0.5)
            .expect("a clamped channel is a byte")
    };
    [
        to_byte(1.402f32.mul_add(cr, y)),
        to_byte(0.714_136f32.mul_add(-cr, 0.344_136f32.mul_add(-cb, y))),
        to_byte(1.772f32.mul_add(cb, y)),
        255,
    ]
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Gpu {
    /// One device for every test here. Windows' shader converter can crash when two threads
    /// open the first DirectX devices of a program together.
    fn shared() -> Option<&'static Self> {
        static GPU: LazyLock<Option<Gpu>> = LazyLock::new(Gpu::new);
        GPU.as_ref()
    }

    fn new() -> Option<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster_block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            ..Default::default()
        }));
        let Ok(adapter) = adapter else {
            eprintln!("no wgpu adapter: the tile is not drawn on a device here");
            return None;
        };
        let (device, queue) =
            pollster_block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("request a default device from the adapter");
        Some(Self { device, queue })
    }

    /// Draw `picture` in an `SIDE` x `SIDE` tile and read back its centre pixel.
    fn draw(&self, picture: &Arc<Picture>) -> [u8; 4] {
        self.draw_view(picture, View::WHOLE)
    }

    /// Like [`Self::draw`], showing only `part` of the picture.
    fn draw_view(&self, picture: &Arc<Picture>, part: View) -> [u8; 4] {
        let mut pipeline = TilePipeline::new(&self.device, &self.queue, TARGET_FORMAT);
        self.draw_with(&mut pipeline, picture, part)
    }

    /// [`Self::draw`] with a pipeline kept between draws, as iced keeps it between frames.
    fn draw_with(
        &self,
        pipeline: &mut TilePipeline,
        picture: &Arc<Picture>,
        part: View,
    ) -> [u8; 4] {
        let size = wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        };
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tile test target"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let primitive =
            TilePrimitive::new(camera(), Arc::clone(picture), GpuSlot::default()).with_view(part);
        let edge = f32::from(u8::try_from(SIDE).expect("small tile"));
        let bounds = Rectangle::new(iced::Point::ORIGIN, Size::new(edge, edge));
        let viewport = Viewport::with_physical_size(Size::new(SIDE, SIDE), Scale::default());
        primitive.prepare(pipeline, &self.device, &self.queue, &bounds, &viewport);

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("tile test pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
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
            assert!(primitive.draw(pipeline, &mut pass), "the tile drew nothing");
        }
        let read = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tile test read-back"),
            size: u64::from(READ_ROW * SIDE),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(READ_ROW),
                    rows_per_image: Some(SIDE),
                },
            },
            size,
        );
        self.queue.submit([encoder.finish()]);
        read.slice(..).map_async(wgpu::MapMode::Read, |mapped| {
            assert!(mapped.is_ok(), "map the read-back buffer: {mapped:?}");
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("wait for the tile to draw");
        let bytes = read
            .slice(..)
            .get_mapped_range()
            .expect("read the mapped read-back buffer");
        let centre = usize::try_from(READ_ROW * (SIDE / 2) + 4 * (SIDE / 2)).expect("small");
        bytes
            .get(centre..)
            .and_then(|rest| rest.get(..4))
            .and_then(|px| px.try_into().ok())
            .expect("the centre pixel is in the read-back buffer")
    }
}

fn pollster_block_on<F: Future>(future: F) -> F::Output {
    iced::futures::executor::block_on(future)
}

fn camera() -> FrameTarget {
    FrameTarget {
        user: UserId::new("@bob:example.org"),
        device: DeviceId::new("BOBPHONE"),
        track: VideoTrack::Camera,
    }
}

/// A tile asks for a frame only when a picture came that it has not drawn, so a window whose
/// tiles have nothing new is not drawn again.
#[test]
fn a_tile_wants_a_frame_for_a_newer_picture_alone() {
    let bounds = Rectangle::with_size(Size::new(8.0, 8.0));
    let away = mouse::Cursor::Unavailable;
    let mut frames = VideoFrames::default();
    show(&mut frames, &camera(), pixels(1, vec![1; 4])).expect("a valid picture");
    let track = frames.picture(&camera()).expect("the picture is kept").clone();
    let tile = VideoTile::new(camera(), track, GpuSlot::default());
    let mut drawn = Drawn::default();
    let mut wants = |event: Event| {
        let asked: Option<shader::Action<()>> = tile.update(&mut drawn, &event, bounds, away);
        let _ = shader::Program::<()>::draw(&tile, &drawn, away, bounds);
        asked.is_some()
    };
    assert!(!wants(Event::Window(iced::window::Event::Focused)));
    assert!(!wants(Event::Waken), "drawn already");

    let mut in_place = frames.in_place();
    show(&mut in_place, &camera(), pixels(1, vec![2; 4])).expect("a valid picture");
    assert!(!in_place.left_over);
    assert!(wants(Event::Waken), "a newer picture");
    assert!(!wants(Event::Waken), "drawn already");
}

/// What the window is built from (which tracks have a picture, and of what size) changes only
/// when the window is to be built again.
#[test]
fn pictures_shown_in_place_leave_what_the_window_is_built_from_alone() {
    let mut frames = VideoFrames::default();
    let sizes = |frames: &VideoFrames| -> Vec<u32> {
        frames.pictures().map(|(_, picture)| picture.width).collect()
    };
    let put = |frames: &VideoFrames, side: u32| {
        let texels = usize::try_from(side.pow(2)).expect("small picture");
        let mut sink = frames.in_place();
        show(&mut sink, &camera(), pixels(side, vec![0; texels * 4])).expect("a valid picture");
        sink.left_over
    };
    assert!(put(&frames, 1), "its first picture");
    assert!(sizes(&frames).is_empty());
    frames.settle();
    assert_eq!(sizes(&frames), [1]);
    assert!(!put(&frames, 1));

    assert!(put(&frames, 2), "another size");
    assert!(put(&frames, 1), "not shown before the one that waits");
    assert_eq!(sizes(&frames), [1]);
    frames.settle();
    let newest = frames.picture(&camera()).expect("kept").newest();
    assert_eq!((newest.width, sizes(&frames)), (1, vec![1]), "the last one stands");

    let mut sink = frames.in_place();
    photon_api::frames::FrameSink::clear(&mut sink, &camera());
    assert!(sink.left_over, "its tile is to go");
    frames.settle();
    assert!(sizes(&frames).is_empty());
}
