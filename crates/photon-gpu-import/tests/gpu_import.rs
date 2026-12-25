//! A VAAPI-decoded picture imported into a wgpu Vulkan device as DMA-BUFs and converted to
//! RGBA on the GPU, compared with the same picture read back and converted on the CPU.
//!
//! Skips without VAAPI H.264, or without a Vulkan adapter on the decoder's GPU that can
//! import DMA-BUFs (CI has neither).

#![cfg(target_os = "linux")]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::as_conversions,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

mod common;

use photon_codec::vaapi::H264Encoder;
use photon_codec::vaapi::h264_decode::H264Decoder;
use photon_codec::video::VideoEncoder;
use photon_gpu_import::{GpuImporter, NV12, Nv12, Plane};

use common::{HEIGHT, WIDTH, assert_same, fixture, read_texture, target, vulkan_device};

#[test]
fn a_decoded_picture_imports_and_converts_like_the_cpu_path() {
    let Ok(mut encoder) = H264Encoder::new(WIDTH, HEIGHT, 2_000) else {
        eprintln!("skipping: no VAAPI H.264 encoder");
        return;
    };
    let Ok(mut decoder) = H264Decoder::new() else {
        eprintln!("skipping: no VAAPI H.264 decoder");
        return;
    };
    let Some((device, queue)) = vulkan_device() else {
        eprintln!("skipping: no Vulkan device with DMA-BUF import on the decoder's GPU");
        return;
    };
    let importer = GpuImporter::new(&device);

    let packets = VideoEncoder::encode(&mut encoder, &fixture()).expect("encode");
    let packet = packets.first().expect("a keyframe for the first picture");
    let mut pictures = decoder
        .decode_packet_on_gpu(packet.data.as_bytes())
        .expect("decode on the GPU");
    assert!(!pictures.is_empty(), "the keyframe decodes to a picture");

    let target = target(&device);

    // Import before reading back, so a decode the export did not wait for would show.
    {
        let exported = match pictures.export(0) {
            Ok(exported) => exported,
            Err(e) => {
                eprintln!("skipping: this driver does not export pictures ({e})");
                return;
            }
        };
        let layout = *exported.layout();
        assert!(layout.height >= HEIGHT);
        let plane = |index: usize| {
            let p = layout.planes[index];
            Plane {
                fd: exported.fd(p.object).expect("the plane's object has an fd"),
                offset: p.offset,
                stride: p.pitch,
            }
        };
        assert_eq!(layout.drm_format, NV12);
        let picture = Nv12 {
            modifier: layout.modifier,
            width: WIDTH,
            height: HEIGHT,
            luma: plane(0),
            chroma: plane(1),
        };
        eprintln!("modifier {:#018x}", layout.modifier);
        importer
            .import(&device, &queue, &picture, &target)
            .unwrap_or_else(|e| panic!("import: {e} ({:?})", std::error::Error::source(&e)));
    }
    let gpu = read_texture(&device, &queue, &target);

    let cpu = pictures.read_back(0).expect("read back the same picture");
    assert_same(&gpu, &cpu);
}
