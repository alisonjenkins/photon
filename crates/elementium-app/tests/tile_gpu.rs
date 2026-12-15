//! Decoded pictures lent to the call tiles' frame sink on a real device: converted on the
//! GPU, staged for the tile, and their surfaces handed back to the decoder.
//!
//! Skips without VAAPI H.264, a driver that lends pictures, or a Vulkan adapter on the
//! decoder's GPU that can import DMA-BUFs (CI has none of them).

#![cfg(target_os = "linux")]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::as_conversions,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use elementium_app::call::tile_frames::{Staged, TileFrames};
use elementium_app::call::tile_gpu::decoder_gpu;
use elementium_codec::vaapi::H264Encoder;
use elementium_codec::vaapi::h264_decode::{H264Decoder, MAX_LEASES};
use elementium_codec::video::VideoEncoder;
use elementium_platform::call_media::{FrameSlot, SlotFrame};
use elementium_types::media::I420Frame;
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_api::ids::{DeviceId, UserId};
use photon_core::call::frames::show_frame;

/// One flat colour, so H.264 keeps it to within a step or two.
const LUMA: u8 = 160;
const CB: u8 = 100;
const CR: u8 = 150;
const TOLERANCE: u8 = 6;

fn flat(width: u32, height: u32) -> I420Frame {
    let (cols, rows) = (width as usize, height as usize);
    I420Frame::from_planes(
        width,
        height,
        &vec![LUMA; cols * rows],
        &vec![CB; (cols / 2) * (rows / 2)],
        &vec![CR; (cols / 2) * (rows / 2)],
        0,
    )
    .expect("fixture frame")
}

/// BT.601 full range to 8-bit sRGB, as the tile shader and the importer do it.
fn expected_rgb() -> [u8; 3] {
    let (y, cb, cr) = (
        f32::from(LUMA) / 255.0,
        f32::from(CB) / 255.0 - 0.5,
        f32::from(CR) / 255.0 - 0.5,
    );
    let to_byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        to_byte(1.402f32.mul_add(cr, y)),
        to_byte((-0.344_136f32).mul_add(cb, (-0.714_136f32).mul_add(cr, y))),
        to_byte(1.772f32.mul_add(cb, y)),
    ]
}

/// The renderer's device as the app gets it: the decoder's GPU, with DMA-BUF import.
fn renderer() -> Option<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo)> {
    let gpu = decoder_gpu()?;
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let adapters = bevy::tasks::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
    let adapter = adapters.into_iter().find(|adapter| {
        let info = adapter.get_info();
        info.vendor == gpu.vendor && info.device == gpu.device
    })?;
    let import = wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
    if !adapter.features().contains(import) {
        return None;
    }
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("tile_gpu test"),
        required_features: import,
        ..Default::default()
    }))
    .expect("request a device the adapter offers");
    Some((device, queue, adapter.get_info()))
}

fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Vec<u8> {
    let row = texture.width() * 4;
    assert!(row.is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("tile_gpu readback"),
        size: u64::from(row * texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |mapped| {
        mapped.expect("map the readback buffer");
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("readback finishes");
    buffer.get_mapped_range(..).expect("mapped").to_vec()
}

fn target() -> FrameTarget {
    FrameTarget {
        user: UserId::new("@a:example.org"),
        device: DeviceId::new("DEVICE"),
        track: VideoTrack::Camera,
    }
}

/// Encode and decode `pictures` flat pictures of `width` x `height`, showing each through
/// `frames` as the tiles do, and check each GPU picture's size and colour.
fn show_stream(
    frames: &mut TileFrames,
    renderer: &(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo),
    (width, height): (u32, u32),
    pictures: usize,
) -> Option<u64> {
    let mut encoder = H264Encoder::new(width, height, 2_000).ok()?;
    let mut decoder = H264Decoder::new().ok()?;
    let slot = FrameSlot::default();
    let want = expected_rgb();
    for step in 0..pictures {
        for packet in VideoEncoder::encode(&mut encoder, &flat(width, height)).expect("encode") {
            let Some(frame) = decoder
                .decode_packet_for_slot(packet.data.as_bytes())
                .expect("decode")
            else {
                continue;
            };
            if step == 0 && matches!(frame, SlotFrame::Picture(_)) {
                eprintln!("skipping: this driver does not lend pictures");
                return None;
            }
            assert!(
                matches!(frame, SlotFrame::Gpu(_)),
                "picture {step} was read back: a lease shown on a tile was not handed back"
            );
            show_frame(frames, &target(), &slot, frame).expect("the tile imports the lease");
            let Some(Staged::Gpu(picture)) = frames.take(&target()) else {
                panic!("picture {step} staged nothing on the GPU");
            };
            assert_eq!(
                (picture.extent.x, picture.extent.y),
                (width, height),
                "the converted picture is the decoded size"
            );
            let pixels = read_texture(&renderer.0, &renderer.1, &picture.texture);
            let centre = ((height / 2 * width + width / 2) * 4) as usize;
            for (channel, &want) in want.iter().enumerate() {
                let got = pixels[centre + channel];
                assert!(
                    got.abs_diff(want) <= TOLERANCE,
                    "picture {step} channel {channel} is {got}, the CPU path gives {want}"
                );
            }
        }
    }
    Some(slot.frame_counts().imported_gpu)
}

#[test]
fn lent_pictures_convert_on_the_tiles_device_and_go_back_to_the_decoder() {
    let Some(renderer) = renderer() else {
        eprintln!("skipping: no Vulkan device with DMA-BUF import on the decoder's GPU");
        return;
    };
    let mut frames = TileFrames::default();
    frames.connect_gpu(
        renderer.0.clone(),
        renderer.1.clone(),
        &renderer.2,
        decoder_gpu(),
    );
    // More pictures than the decoder lends at once: each must come back.
    let pictures = MAX_LEASES * 3;
    let Some(imported) = show_stream(&mut frames, &renderer, (320, 240), pictures) else {
        return;
    };
    assert_eq!(imported, pictures as u64);

    let imported = show_stream(&mut frames, &renderer, (640, 480), 2).expect("a second stream");
    assert_eq!(
        imported, 2,
        "a new size gets a new texture and still imports"
    );
}
