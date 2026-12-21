//! A call started while the window is minimised gets its remote camera as real VAAPI
//! DMA-BUFs through the core's frame pump. Frames that arrive before the call area first
//! draws are dropped as not ready and the track stays on the GPU; once it draws, every frame
//! is imported with no CPU copy.
//!
//! The call runs the real call owner over fake media: no network and no sound. Skips without
//! VAAPI H.264, a driver that lends pictures, or a Vulkan adapter on the decoder's GPU that
//! can import DMA-BUFs (CI has none of them).

#![cfg(target_os = "linux")]
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::as_conversions,
    clippy::arithmetic_side_effects
)]

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use elementium_client::fake::FakeClient;
use elementium_codec::vaapi::H264Encoder;
use elementium_codec::vaapi::h264_decode::H264Decoder;
use elementium_codec::video::VideoEncoder;
use elementium_platform::call_media::{SlotFrame, TrackKind};
use elementium_types::media::I420Frame;
use iced::advanced::renderer::Scale;
use iced::mouse;
use iced::wgpu;
use iced::widget::shader::{self, Pipeline, Primitive, Viewport};
use iced::{Rectangle, Size};
use photon_api::Frontend;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::tiles::TileTrack;
use photon_core::{CallShared, Core, FakeCore, FakePort};
use photon_gpu_import::decoder_gpu;
use photon_iced::shell::{Message, Shell};
use photon_iced::tile::{ConnectPipeline, GpuConnector};
use photon_iced::video::{PictureFormat, VideoFrames};

const ROOM: &str = "!general:example.org";
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
/// Frames the decoder lends while the call area has not drawn yet.
const MINIMISED_FRAMES: usize = 5;
/// Frames after it draws, each of which must be imported.
const SHOWN_FRAMES: usize = 30;
/// Long enough for the fake call to connect on a busy machine; it takes milliseconds.
const CONNECT_WAIT: Duration = Duration::from_secs(10);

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
            label: Some("minimised call test"),
            required_features: import,
            ..Default::default()
        }))
        .expect("request a device the adapter offers");
    Some((device, queue))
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

fn flat() -> I420Frame {
    let (cols, rows) = (WIDTH as usize, HEIGHT as usize);
    I420Frame::from_planes(
        WIDTH,
        HEIGHT,
        &vec![160; cols * rows],
        &vec![100; (cols / 2) * (rows / 2)],
        &vec![150; (cols / 2) * (rows / 2)],
        0,
    )
    .expect("fixture frame")
}

/// A shell whose core runs `harness`'s call owner, and that call's service.
fn shell_over(harness: &FakeCallHarness) -> (Shell<FakeCore>, Arc<CallShared>) {
    static CALLS: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    let handle = CALLS
        .get_or_init(|| tokio::runtime::Runtime::new().expect("a tokio runtime"))
        .handle()
        .clone();
    let (core, signed_out) = Core::new(FakePort::new(FakeClient::new()));
    let calls = Arc::clone(core.calls());
    calls.wire(
        Arc::new(harness.clone()),
        Arc::new(move |task| {
            handle.spawn(task);
        }),
    );
    (Shell::new(Arc::new(core), signed_out), calls)
}

fn wait_for_remote_camera(calls: &CallShared) -> TileTrack {
    let start = Instant::now();
    loop {
        if let Some(camera) = calls
            .detail()
            .1
            .tiles
            .into_iter()
            .find(|tile| tile.participant.is_some() && tile.kind == TrackKind::Camera)
        {
            return camera;
        }
        assert!(start.elapsed() < CONNECT_WAIT, "no remote camera tile");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_call_started_minimised_moves_to_zero_copy_once_the_call_area_draws() {
    let Some(gpu) = device() else {
        eprintln!("skipping: no Vulkan device with DMA-BUF import on the decoder's GPU");
        return;
    };
    let (Ok(mut encoder), Ok(mut decoder)) =
        (H264Encoder::new(WIDTH, HEIGHT, 2_000), H264Decoder::new())
    else {
        eprintln!("skipping: no VAAPI H.264 encoder and decoder");
        return;
    };
    let harness = FakeCallHarness::with_default_peer();
    let (mut shell, calls) = shell_over(&harness);
    calls.start(ROOM).expect("the call starts");
    let camera = wait_for_remote_camera(&calls);
    let _ = shell.update(Message::CoreChanged);

    let mut shown = 0;
    while shown < MINIMISED_FRAMES + SHOWN_FRAMES {
        for packet in VideoEncoder::encode(&mut encoder, &flat()).expect("encode") {
            let Some(frame) = decoder
                .decode_packet_for_slot(packet.data.as_bytes())
                .expect("decode")
            else {
                continue;
            };
            let SlotFrame::Gpu(lease) = frame else {
                assert_eq!(shown, 0, "the decoder stopped lending pictures");
                eprintln!("skipping: this driver does not lend pictures");
                return;
            };
            if shown == MINIMISED_FRAMES {
                connect_like_the_call_area(&gpu, shell.gui().call().video());
            }
            camera.slot.put_gpu(lease);
            let _ = shell.update(Message::CoreChanged);
            let picture = shell
                .gui()
                .call()
                .video()
                .picture(&camera.target)
                .map(|picture| picture.format);
            if shown < MINIMISED_FRAMES {
                assert_eq!(picture, None, "frame {shown} drawn before the call area");
            } else {
                assert_eq!(picture, Some(PictureFormat::Gpu), "frame {shown}");
            }
            assert!(
                camera.slot.takes_gpu_frames(),
                "frame {shown} moved the track to CPU copies"
            );
            shown += 1;
        }
    }
    let counts = camera.slot.frame_counts();
    assert_eq!(counts.cpu_copied, 0, "a frame was copied to memory");
    assert_eq!(counts.imported_gpu, SHOWN_FRAMES as u64);
}
