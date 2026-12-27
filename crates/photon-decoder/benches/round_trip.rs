//! What decoding in a confined child costs over decoding here (spec 010, outcome 5): under
//! 1 ms more for a 720p picture, under 0.5 ms more for an Opus packet.
//!
//! `cargo bench -p photon-decoder`. Uses the processor only.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    missing_docs,
    reason = "criterion's macros"
)]

use criterion::{Criterion, criterion_group, criterion_main};

#[cfg(any(
    target_os = "freebsd",
    target_os = "linux",
    target_os = "macos",
    target_os = "openbsd",
    windows
))]
fn round_trip(c: &mut Criterion) {
    use std::sync::Arc;

    use photon_codec::{OpusDecoder, OpusEncoder, Vp8Decoder, Vp8Encoder};
    use photon_decoder::host::DecoderHost;
    #[cfg(target_os = "linux")]
    use photon_decoder::linux::LinuxSandbox as Sandbox;
    #[cfg(any(target_os = "freebsd", target_os = "macos", target_os = "openbsd"))]
    use photon_decoder::unix::UnixSandbox as Sandbox;
    #[cfg(windows)]
    use photon_decoder::windows::WindowsSandbox as Sandbox;
    use photon_decoder::wire::{MediaKind, TrackCodec};
    use photon_types::{AudioFrame, I420Frame};

    let host = |kind| {
        let sandbox = Sandbox::with_program(
            env!("CARGO_BIN_EXE_decoder-probe"),
            [photon_decoder::DECODER_ARGUMENT],
        );
        // Without a pause between packets, which a track in a call would be stopped for.
        DecoderHost::new(Arc::new(sandbox), kind).for_files()
    };

    for (name, width, height) in [("vp8 720p", 1280_u32, 720_u32), ("vp8 1080p", 1920, 1080)] {
        let luma = usize::try_from(width.saturating_mul(height)).unwrap();
        let y: Vec<u8> = (0..luma).map(|i| (i / 7 % 200).to_le_bytes()[0]).collect();
        let chroma = vec![120; luma / 4];
        let picture = I420Frame::from_planes(width, height, &y, &chroma, &chroma, 0).unwrap();
        let mut encoder = Vp8Encoder::new(width, height, 2_000, 30).unwrap();
        let packets = encoder.encode(&picture).unwrap();
        let packet = &packets.first().expect("a keyframe").data;

        let mut group = c.benchmark_group(name);
        let mut here = Vp8Decoder::new().unwrap();
        group.bench_function("in this process", |b| {
            b.iter(|| here.decode(packet).unwrap());
        });
        let mut there = host(MediaKind::Video).track(TrackCodec::Vp8);
        group.bench_function("in a confined child", |b| {
            b.iter(|| there.decode(packet.as_bytes()).unwrap());
        });
        group.finish();
    }

    let tone = AudioFrame {
        sample_rate: 48_000,
        channels: 2,
        data: (0..1920_u16).map(|i| (f32::from(i) * 0.05).sin()).collect(),
        timestamp_us: 0,
    };
    let packet = OpusEncoder::new(48_000, 2).unwrap().encode(&tone).unwrap();
    let mut group = c.benchmark_group("opus 20 ms");
    let mut here = OpusDecoder::new(48_000, 2).unwrap();
    group.bench_function("in this process", |b| {
        b.iter(|| here.decode(&packet, 960).unwrap());
    });
    let mut there = host(MediaKind::Audio).track(TrackCodec::Opus);
    group.bench_function("in a confined child", |b| {
        b.iter(|| there.decode(packet.as_bytes()).unwrap());
    });
    group.finish();
}

#[cfg(not(any(
    target_os = "freebsd",
    target_os = "linux",
    target_os = "macos",
    target_os = "openbsd",
    windows
)))]
fn round_trip(_: &mut Criterion) {}

criterion_group!(benches, round_trip);
criterion_main!(benches);
