//! H.264 goes to the graphics card's child first and to the software one when that fails,
//! without a lost picture. The card's child is a stand-in here, except in the ignored test.
#![cfg(target_os = "linux")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use photon_codec::h264_codec::H264Encoder;
use photon_codec::{RemoteDecoders as _, RemoteVideoDecoder, VideoCodec};
use photon_decoder::SandboxedDecoders;
use photon_decoder::link::{DecoderSandbox, SpawnError, Started};
use photon_decoder::linux::LinuxSandbox;
use photon_decoder::wire::MediaKind;
use photon_platform::{DecodedMedia, SlotFrame};
use photon_types::{I420Frame, PlaintextMedia, VideoPicture};

const PROBE: &str = env!("CARGO_BIN_EXE_decoder-probe");
const WIDTH: u32 = 640;
const HEIGHT: u32 = 352;

fn real() -> LinuxSandbox {
    LinuxSandbox::with_program(PROBE, [photon_decoder::DECODER_ARGUMENT])
}

/// The real software child, and a card's child that behaves as told.
struct BadCard {
    how: &'static str,
    started: Arc<AtomicU32>,
}

impl DecoderSandbox for BadCard {
    fn spawn(&self, kind: MediaKind) -> Result<Started, SpawnError> {
        if kind != MediaKind::VideoOnCard {
            return real().spawn(kind);
        }
        self.started.fetch_add(1, Ordering::Relaxed);
        LinuxSandbox::with_program(PROBE, ["--hostile", self.how]).spawn(kind)
    }
}

/// Stripes that move with `n`, so that each picture needs the one before it.
fn moving(n: u8) -> I420Frame {
    let plane = |width: u32, height: u32| -> Vec<u8> {
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (x + y / 4 + u32::from(n) * 3).to_le_bytes()[0]))
            .collect()
    };
    let chroma = plane(WIDTH / 2, HEIGHT / 2);
    I420Frame::from_planes(WIDTH, HEIGHT, &plane(WIDTH, HEIGHT), &chroma, &chroma, 0).unwrap()
}

/// A keyframe and the pictures after it.
fn stream(pictures: u8) -> Vec<PlaintextMedia> {
    let mut encoder = H264Encoder::new(WIDTH, HEIGHT, 800, 30).unwrap();
    (0..pictures)
        .flat_map(|n| encoder.encode(&moving(n)).unwrap())
        .map(|frame| frame.data)
        .collect()
}

fn shows(decoder: &mut dyn RemoteVideoDecoder, packet: &PlaintextMedia) -> bool {
    match decoder.decode(packet, false) {
        Ok(Some(SlotFrame::Picture(picture))) => {
            (picture.width(), picture.height()) == (WIDTH, HEIGHT)
        }
        _ => false,
    }
}

#[test]
fn whatever_goes_wrong_on_the_card_the_picture_is_shown() {
    let packets = stream(4);
    for (how, starts) in [
        // No card, or one that cannot be confined: never tried again.
        ("gone", 1),
        ("unconfined", 1),
        ("forbidden-ioctl", 1),
        // May have been the packet: a few streams get to try.
        ("exit", 3),
        ("abort", 3),
        ("narrow-rows", 3),
    ] {
        let started = Arc::<AtomicU32>::default();
        let decoders = SandboxedDecoders::new(Arc::new(BadCard {
            how,
            started: Arc::clone(&started),
        }));
        for track in 0..5 {
            let mut video = decoders.video(VideoCodec::H264, Some("camera")).unwrap();
            for (n, packet) in packets.iter().enumerate() {
                // Another track's crash can leave the card's child waiting to start again.
                assert!(
                    shows(video.as_mut(), packet),
                    "{how}: track {track}, packet {n}"
                );
            }
            assert!(video.paused().is_none(), "{how}");
        }
        assert!(started.load(Ordering::Relaxed) <= starts, "{how}");
    }
}

/// Without its keyframe a stream cannot move, so the caller has to hear of it and ask.
#[test]
fn a_stream_that_loses_the_card_midway_asks_for_a_keyframe() {
    let packets = stream(2);
    let decoders = SandboxedDecoders::new(Arc::new(BadCard {
        how: "exit",
        started: Arc::default(),
    }));
    let mut video = decoders.video(VideoCodec::H264, None).unwrap();
    assert!(video.decode(&packets[1], false).is_err());
    assert!(shows(video.as_mut(), &packets[0]));
}

/// Needs an AMD graphics card, and uses it for a moment:
/// `cargo test -p photon-decoder --test on_card -- --ignored`.
#[test]
#[ignore = "needs a graphics card this knows"]
fn the_card_decodes_inside_the_sandbox() {
    let decoders = SandboxedDecoders::new(Arc::new(real()));
    let software = SandboxedDecoders::new(Arc::new(BadCard {
        how: "gone",
        started: Arc::default(),
    }));
    let mut on_card = decoders.video(VideoCodec::H264, None).unwrap();
    let mut in_software = software.video(VideoCodec::H264, None).unwrap();
    for (n, packet) in stream(60).iter().enumerate() {
        let planes = |decoder: &mut dyn RemoteVideoDecoder| match decoder.decode(packet, false) {
            Ok(Some(SlotFrame::Picture(VideoPicture::I420(picture)))) => [
                picture.y().to_vec(),
                picture.u().to_vec(),
                picture.v().to_vec(),
            ],
            Ok(_) => panic!("packet {n} showed nothing"),
            Err(error) => panic!("packet {n}: {error}"),
        };
        let same = planes(on_card.as_mut()) == planes(in_software.as_mut());
        assert!(same, "packet {n}: the picture differs");
    }
    let stats = decoders.stats();
    let card = stats
        .iter()
        .find(|stats| stats.media == DecodedMedia::VideoOnCard)
        .unwrap();
    assert_eq!(
        (card.children, card.crashes, card.packets, card.dropped),
        (1, 0, 60, 0)
    );
}

/// As above, on the same card: pictures stay in its memory, two at a time, and a surface that
/// comes back is used again.
#[test]
#[ignore = "needs a graphics card this knows"]
fn the_card_lends_its_pictures() {
    let decoders = SandboxedDecoders::new(Arc::new(real()));
    let mut video = decoders.video(VideoCodec::H264, None).unwrap();
    let packets = stream(60);
    let mut decode = |n: usize| match video.decode(&packets[n], true) {
        Ok(Some(SlotFrame::Gpu(lease))) => Some(lease),
        Ok(Some(SlotFrame::Picture(_))) => None,
        Ok(None) => panic!("packet {n} showed nothing"),
        Err(error) => panic!("packet {n}: {error}"),
    };
    let first = decode(0).expect("the first is lent");
    let second = decode(1).expect("and the second");
    assert_ne!(first.key(), second.key());
    let layout = first.layout();
    assert_eq!((layout.width, layout.height), (WIDTH, HEIGHT));
    assert!(decode(2).is_none(), "the decoder keeps the rest for itself");
    let back = first.key();
    drop(first);
    let mut used_again = false;
    for n in 3..packets.len() {
        let lease = decode(n).unwrap_or_else(|| panic!("packet {n} was not lent"));
        assert_ne!(
            lease.key(),
            second.key(),
            "one still being read is left alone"
        );
        used_again |= lease.key() == back;
    }
    assert!(used_again);
}
