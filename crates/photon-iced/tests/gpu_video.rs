//! A decoded H.264 stream shown through iced's frame sink on a real device: imported as
//! DMA-BUFs, never copied to memory, and drawn by the tile shader in the right colour.
//!
//! Skips without VAAPI H.264, a driver that lends pictures, or a Vulkan adapter on the
//! decoder's GPU that can import DMA-BUFs (CI has none of them).

#![cfg(target_os = "linux")]
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::as_conversions,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use std::sync::Arc;

use photon_codec::vaapi::H264Encoder;
use photon_codec::vaapi::h264_decode::H264Decoder;
use photon_codec::video::VideoEncoder;
use photon_platform::call_media::{FrameSlot, SlotFrame};
use photon_types::media::I420Frame;
use iced::advanced::renderer::Scale;
use iced::mouse;
use iced::wgpu;
use iced::widget::shader::{self, Pipeline, Primitive, Viewport};
use iced::{Rectangle, Size};
use photon_api::frames::{FrameSink, FrameTarget, GpuRefusal, VideoTrack};
use photon_api::ids::{DeviceId, UserId};
use photon_core::call::frames::{Rejected, show_frame};
use photon_gpu_import::decoder_gpu;
use photon_iced::tile::{ConnectPipeline, GpuConnector, TilePipeline, TilePrimitive};
use photon_iced::video::{PictureFormat, VideoFrames};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
/// One flat colour, so H.264 keeps it to within a step or two.
const LUMA: u8 = 160;
/// The colour of a second stream, far enough from the first to tell them apart.
const OTHER_LUMA: u8 = 60;
const CB: u8 = 100;
const CR: u8 = 150;
const TOLERANCE: u8 = 6;
/// A tile of the picture's own shape, so the picture fills it.
const TILE: (u32, u32) = (64, 48);
const FRAMES: usize = 12;

fn flat(luma: u8) -> I420Frame {
    let (cols, rows) = (WIDTH as usize, HEIGHT as usize);
    I420Frame::from_planes(
        WIDTH,
        HEIGHT,
        &vec![luma; cols * rows],
        &vec![CB; (cols / 2) * (rows / 2)],
        &vec![CR; (cols / 2) * (rows / 2)],
        0,
    )
    .expect("fixture frame")
}

/// BT.601 studio range to 8-bit sRGB, as the tile shader does it.
fn expected_rgb(luma: u8) -> [u8; 3] {
    let (y, cb, cr) = (
        (f32::from(luma) - 16.0) / 219.0,
        (f32::from(CB) - 128.0) / 224.0,
        (f32::from(CR) - 128.0) / 224.0,
    );
    let to_byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        to_byte(1.402f32.mul_add(cr, y)),
        to_byte((-0.344_136f32).mul_add(cb, (-0.714_136f32).mul_add(cr, y))),
        to_byte(1.772f32.mul_add(cb, y)),
    ]
}

/// A device as iced creates one: the decoder's GPU, with DMA-BUF import.
fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let gpu = decoder_gpu()?;
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let adapters =
        iced::futures::executor::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
    let adapter = adapters.into_iter().find(|adapter| {
        let info = adapter.get_info();
        info.vendor == gpu.vendor && info.device == gpu.device
    })?;
    let import = wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
    if !adapter.features().contains(import) {
        eprintln!("skipping: the decoder's GPU cannot import DMA-BUFs in Vulkan");
        return None;
    }
    let (device, queue) =
        iced::futures::executor::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("gpu_video test"),
            required_features: import,
            ..Default::default()
        }))
        .expect("request a device the adapter offers");
    Some((device, queue))
}

fn camera() -> FrameTarget {
    FrameTarget {
        user: UserId::new("@a:example.org"),
        device: DeviceId::new("DEVICE"),
        track: VideoTrack::Camera,
    }
}

fn screen() -> FrameTarget {
    FrameTarget {
        track: VideoTrack::Screen,
        ..camera()
    }
}

/// Run the call area's one-pixel connector for one frame, as iced does before any tile.
fn connect_like_the_call_area((device, queue): &(wgpu::Device, wgpu::Queue), frames: &VideoFrames) {
    let connector = GpuConnector::new(frames.gpu().clone());
    let bounds = Rectangle::new(iced::Point::ORIGIN, Size::new(1.0, 1.0));
    let primitive =
        shader::Program::<()>::draw(&connector, &(), mouse::Cursor::Unavailable, bounds);
    let mut pipeline = ConnectPipeline::new(device, queue, wgpu::TextureFormat::Rgba8Unorm);
    let viewport = Viewport::with_physical_size(Size::new(1, 1), Scale::default());
    primitive.prepare(&mut pipeline, device, queue, &bounds, &viewport);
}

/// Decode a flat stream of `luma` and hand each lent frame to `show`; `None` if this machine
/// cannot.
fn decode(luma: u8, frames: usize, mut show: impl FnMut(SlotFrame)) -> Option<()> {
    let mut encoder = H264Encoder::new(WIDTH, HEIGHT, 2_000).ok()?;
    let mut decoder = H264Decoder::new().ok()?;
    let mut shown = 0;
    while shown < frames {
        for packet in VideoEncoder::encode(&mut encoder, &flat(luma)).expect("encode") {
            let Some(frame) = decoder
                .decode_packet_for_slot(packet.data.as_bytes())
                .expect("decode")
            else {
                continue;
            };
            if shown == 0 && matches!(frame, SlotFrame::Picture(_)) {
                eprintln!("skipping: this driver does not lend pictures");
                return None;
            }
            show(frame);
            shown += 1;
        }
    }
    Some(())
}

/// Draw the track's picture in a `TILE` target of `format` and read back its centre pixel.
fn draw_centre(
    gpu: &(wgpu::Device, wgpu::Queue),
    frames: &VideoFrames,
    format: wgpu::TextureFormat,
) -> [u8; 4] {
    let mut pipeline = TilePipeline::new(&gpu.0, &gpu.1, format);
    draw_centre_with(gpu, frames, &mut pipeline, format)
}

/// [`draw_centre`] with a pipeline kept between draws, as iced keeps it between frames.
fn draw_centre_with(
    (device, queue): &(wgpu::Device, wgpu::Queue),
    frames: &VideoFrames,
    pipeline: &mut TilePipeline,
    format: wgpu::TextureFormat,
) -> [u8; 4] {
    let picture = frames.picture(&camera()).expect("a picture is kept").newest();
    let size = wgpu::Extent3d {
        width: TILE.0,
        height: TILE.1,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("gpu_video target"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let primitive = TilePrimitive::new(camera(), Arc::clone(&picture), frames.gpu().clone());
    let bounds = Rectangle::new(iced::Point::ORIGIN, Size::new(TILE.0 as f32, TILE.1 as f32));
    let viewport = Viewport::with_physical_size(Size::new(TILE.0, TILE.1), Scale::default());
    primitive.prepare(pipeline, device, queue, &bounds, &viewport);

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("gpu_video pass"),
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
        assert!(primitive.draw(pipeline, &mut pass));
    }
    let row = TILE.0 * 4;
    assert!(row.is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gpu_video read-back"),
        size: u64::from(row * TILE.1),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &read,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(TILE.1),
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |mapped| {
        mapped.expect("map the read-back buffer");
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("wait for the tile to draw");
    let bytes = read.slice(..).get_mapped_range().expect("mapped");
    let centre = (row * (TILE.1 / 2) + 4 * (TILE.0 / 2)) as usize;
    bytes[centre..centre + 4].try_into().expect("four bytes")
}

#[test]
fn a_gpu_frame_before_iced_connects_its_device_is_dropped_and_the_next_one_imported() {
    let Some(gpu) = device() else {
        eprintln!("skipping: no Vulkan device with DMA-BUF import on the decoder's GPU");
        return;
    };
    let mut frames = VideoFrames::default();
    let slot = FrameSlot::default();
    let mut shown = Vec::new();
    let ran = decode(LUMA, 2, |frame| {
        if shown.len() == 1 {
            connect_like_the_call_area(&gpu, &frames);
        }
        assert!(matches!(frame, SlotFrame::Gpu(_)), "a frame was read back");
        shown.push(show_frame(&mut frames, &camera(), &slot, frame));
    });
    if ran.is_none() {
        return;
    }
    assert_eq!(
        shown,
        [Err(Rejected::GpuRefused(GpuRefusal::NotReady)), Ok(())]
    );
    assert!(slot.takes_gpu_frames(), "the track stays on the GPU");
    let counts = slot.frame_counts();
    assert_eq!((counts.imported_gpu, counts.cpu_copied), (1, 0));
    let picture = frames.picture(&camera()).expect("the second frame is kept").newest();
    assert_eq!(picture.format, PictureFormat::Gpu);
}

#[test]
fn an_accepted_gpu_stream_is_never_copied_to_memory_and_draws_in_the_right_colour() {
    let Some(gpu) = device() else {
        eprintln!("skipping: no Vulkan device with DMA-BUF import on the decoder's GPU");
        return;
    };
    let mut frames = VideoFrames::default();
    connect_like_the_call_area(&gpu, &frames);
    assert!(frames.gpu().is_connected());
    let slot = FrameSlot::default();
    let ran = decode(LUMA, FRAMES, |frame| {
        assert!(matches!(frame, SlotFrame::Gpu(_)), "a frame was read back");
        show_frame(&mut frames, &camera(), &slot, frame).expect("iced imports the lease");
    });
    if ran.is_none() {
        return;
    }

    let counts = slot.frame_counts();
    assert_eq!(counts.cpu_copied, 0, "no frame went through memory");
    assert_eq!(counts.imported_gpu, FRAMES as u64);
    assert!(slot.takes_gpu_frames());

    let picture = frames
        .picture(&camera())
        .expect("the newest picture is kept")
        .newest();
    assert_eq!(picture.format, PictureFormat::Gpu);
    assert_eq!((picture.width, picture.height), (WIDTH, HEIGHT));
    assert!(
        picture.planes().is_none(),
        "nothing was copied out of the buffer"
    );

    // Both target kinds iced picks between: the shader decodes or encodes to suit.
    let want = expected_rgb(LUMA);
    for format in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ] {
        let drawn = draw_centre(&gpu, &frames, format);
        for (channel, &want) in want.iter().enumerate() {
            assert!(
                drawn[channel].abs_diff(want) <= TOLERANCE,
                "{format:?} channel {channel} drew {drawn:?}, the CPU path gives {want:?}"
            );
        }
    }

    // A second track keeps its own texture beside the camera's.
    let screen_slot = FrameSlot::default();
    decode(LUMA, 1, |frame| {
        show_frame(&mut frames, &screen(), &screen_slot, frame).expect("iced imports the lease");
    })
    .expect("the stream decoded above");
    let camera_texture = frames
        .gpu()
        .texture(&camera())
        .expect("the camera's texture");
    let screen_texture = frames
        .gpu()
        .texture(&screen())
        .expect("the screen's texture");
    assert_ne!(camera_texture, screen_texture);

    // A camera that restarts gets a new texture of the same size; the tile iced kept from
    // before must draw the new one.
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut pipeline = TilePipeline::new(&gpu.0, &gpu.1, format);
    draw_centre_with(&gpu, &frames, &mut pipeline, format);
    frames.clear(&camera());
    assert!(frames.gpu().texture(&camera()).is_none());
    assert!(frames.gpu().texture(&screen()).is_some());
    let restarted = FrameSlot::default();
    decode(OTHER_LUMA, 1, |frame| {
        show_frame(&mut frames, &camera(), &restarted, frame).expect("iced imports the lease");
    })
    .expect("the stream decoded above");
    let drawn = draw_centre_with(&gpu, &frames, &mut pipeline, format);
    for (channel, &want) in expected_rgb(OTHER_LUMA).iter().enumerate() {
        assert!(
            drawn[channel].abs_diff(want) <= TOLERANCE,
            "channel {channel} drew {drawn:?} after the restart, the new stream gives {want:?}"
        );
    }
}
