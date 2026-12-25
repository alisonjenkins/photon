//! The confined children as the rest of Photon uses them: behind the decoder traits.
#![cfg(target_os = "linux")]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::sync::Arc;

use photon_codec::{OpusEncoder, RemoteDecoders as _, VideoCodec, Vp8Encoder};
use photon_decoder::SandboxedDecoders;
use photon_decoder::linux::LinuxSandbox;
use photon_platform::DecodedMedia;
use photon_platform::codec::{self as platform, DecoderConfig, EncodedFrame};
use photon_platform::{CodecImpl, DecoderError, SlotFrame, VideoDecoderFactory as _};
use photon_types::{AudioFrame, I420Frame, PlaintextMedia};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

fn decoders() -> SandboxedDecoders {
    let sandbox = LinuxSandbox::with_program(
        env!("CARGO_BIN_EXE_decoder-probe"),
        [photon_decoder::DECODER_ARGUMENT],
    );
    SandboxedDecoders::new(Arc::new(sandbox))
}

/// A grey keyframe.
fn vp8() -> PlaintextMedia {
    let grey = I420Frame::from_planes(
        WIDTH,
        HEIGHT,
        &vec![128; 320 * 180],
        &vec![128; 160 * 90],
        &vec![128; 160 * 90],
        0,
    )
    .expect("the planes fit");
    let mut encoder = Vp8Encoder::new(WIDTH, HEIGHT, 500, 30).unwrap();
    encoder.encode(&grey).unwrap().remove(0).data
}

#[test]
fn a_call_gets_pictures_and_sound() {
    let decoders = decoders();
    let mut video = decoders.video(VideoCodec::Vp8, None).unwrap();
    // The slot would take a GPU frame, and gets pixels as long as the child has no GPU.
    let Some(SlotFrame::Picture(picture)) = video.decode(&vp8(), true).unwrap() else {
        panic!("a keyframe is a picture");
    };
    assert_eq!((picture.width(), picture.height()), (WIDTH, HEIGHT));

    let mut encoder = OpusEncoder::new(48_000, 2).unwrap();
    let silence = AudioFrame {
        sample_rate: 48_000,
        channels: 2,
        data: vec![0.0; 1920],
        timestamp_us: 0,
    };
    let mut audio = decoders.audio(None).unwrap();
    let heard = audio.decode(&encoder.encode(&silence).unwrap()).unwrap();
    assert_eq!((heard.sample_rate, heard.channels), (48_000, 2));
    assert_eq!(heard.data.len(), 1920);
}

#[test]
fn the_counters_name_the_layers_and_the_packets() {
    let decoders = decoders();
    let before = decoders.stats();
    assert!(before.iter().all(|stats| stats.layers.is_none()));

    decoders
        .video(VideoCodec::Vp8, None)
        .unwrap()
        .decode(&vp8(), false)
        .unwrap();
    let video = decoders
        .stats()
        .into_iter()
        .find(|stats| stats.media == DecodedMedia::Video)
        .expect("video is counted");
    assert_eq!((video.children, video.packets, video.dropped), (1, 1, 0));
    assert!(video.round_trip_us.is_some());
    let layers = video.layers.expect("the child said how it is confined");
    assert!(layers.syscalls && layers.limits);
}

#[test]
fn a_codec_without_a_decoder_is_refused_by_name() {
    let Err(error) = decoders().video(VideoCodec::Av1, None) else {
        panic!("there is no AV1 decoder");
    };
    assert!(error.to_string().contains("AV1"), "{error}");
}

#[test]
fn a_game_stream_gets_rgba() {
    let decoders = decoders();
    let codec = platform::VideoCodec::Vp8;
    let mut decoder = decoders.create_decoder(DecoderConfig { codec }).unwrap();
    assert_eq!(
        decoder.implementation(),
        CodecImpl::Software {
            codec: "vp8".to_owned()
        }
    );
    let frame = EncodedFrame {
        data: vp8().into_bytes(),
        keyframe: true,
        timestamp_us: 7,
    };
    let picture = decoder.decode(&frame).unwrap();
    assert_eq!((picture.width, picture.height), (WIDTH, HEIGHT));
    assert_eq!(picture.data.len(), 320 * 180 * 4);
    assert_eq!(picture.timestamp_us, 7);
}

#[test]
fn what_it_says_it_decodes_is_what_it_makes_decoders_for() {
    let decoders = decoders();
    let caps = decoders.capabilities();
    assert!(caps.hardware.is_empty());
    for codec in [
        platform::VideoCodec::Vp8,
        platform::VideoCodec::Vp9,
        platform::VideoCodec::H264,
        platform::VideoCodec::Av1,
    ] {
        let made = decoders.create_decoder(DecoderConfig { codec });
        assert_eq!(made.is_ok(), caps.software.contains(&codec), "{codec:?}");
        if let Err(error) = made {
            assert!(matches!(error, DecoderError::UnsupportedCodec { .. }));
        }
    }
}

mod files {
    //! A video from a file, as `photon-core` reads its packets out of one.

    use photon_decoder::host::{Output, SandboxError, TrackDecoder};
    use photon_decoder::wire::TrackCodec;

    use super::decoders;

    /// Pictures of 128x72, at 10 a second and shown in another order than they are packed,
    /// made with ffmpeg: each packet, and which picture it is.
    const PICTURES: &[u8] = include_bytes!("data/reordered.h264");

    /// Split where each picture's packet starts, which the file marks (an access unit
    /// delimiter).
    fn packets() -> Vec<&'static [u8]> {
        let mark = [0, 0, 0, 1, 9];
        let starts: Vec<usize> = PICTURES
            .windows(mark.len())
            .enumerate()
            .filter_map(|(at, bytes)| (bytes == mark).then_some(at))
            .chain([PICTURES.len()])
            .collect();
        starts
            .iter()
            .zip(starts.iter().skip(1))
            .map(|(&from, &to)| PICTURES.get(from..to).expect("in the file"))
            .collect()
    }

    /// How bright the left half of each picture is: they get brighter as they are shown.
    fn shown(decoder: &mut TrackDecoder, packet: &[u8]) -> Option<u8> {
        match decoder.decode(packet).expect("decoded") {
            Output::Picture(picture) => {
                assert_eq!((picture.width(), picture.height()), (128, 72));
                picture.y().first().copied()
            }
            Output::Nothing => None,
            Output::Samples(_) => panic!("sound from a picture"),
            Output::Lent(_) => panic!("lent though nobody asked"),
        }
    }

    #[test]
    fn pictures_come_out_in_the_order_they_are_shown_and_none_is_lost() {
        let mut decoder = decoders().file_pictures(TrackCodec::H264File);
        let packets = packets();
        let mut bright: Vec<u8> = packets
            .iter()
            .filter_map(|packet| shown(&mut decoder, packet))
            .collect();
        while let Some(more) = shown(&mut decoder, &[]) {
            bright.push(more);
        }
        assert_eq!((bright.len(), packets.len()), (12, 12));
        assert!(bright.is_sorted(), "{bright:?}");
        assert!(bright.last() > bright.first(), "{bright:?}");
    }

    #[test]
    fn a_picture_of_vp9_comes_out() {
        let mut decoder = decoders().file_pictures(TrackCodec::Vp9);
        assert!(decoder.decode(&[1, 2, 3]).is_err());
        let picture = include_bytes!("data/key.vp9");
        let Output::Picture(picture) = decoder.decode(picture).expect("a picture") else {
            panic!("no picture");
        };
        assert_eq!((picture.width(), picture.height()), (64, 48));
    }

    #[test]
    fn sound_comes_out_in_stereo_and_a_broken_packet_is_refused() {
        let mut decoder = decoders().file_sound(TrackCodec::Aac);
        let broken = decoder.decode(&[1, 2, 3]);
        assert!(matches!(broken, Err(SandboxError::Refused(_))), "{broken:?}");
        // Stereo with nothing in it but its end.
        let silent = [0xff, 0xf1, 0x50, 0x80, 1, 0x1f, 0xfc, 0xe0];
        let Output::Samples(samples) = decoder.decode(&silent).expect("silence") else {
            panic!("no sound");
        };
        assert_eq!(samples.len(), 2048);
    }

    #[test]
    fn a_song_comes_out_in_stereo() {
        let mut decoder = decoders().file_sound(TrackCodec::Mp3);
        assert!(decoder.decode(&[1, 2, 3]).is_err());
        // A stereo packet of 32 kbit and 32 kHz with nothing in it.
        let mut silent = vec![0xff, 0xfb, 0x18, 0x00];
        silent.resize(144, 0);
        let Output::Samples(samples) = decoder.decode(&silent).expect("silence") else {
            panic!("no sound");
        };
        assert_eq!(samples.len(), 2 * 1152);
    }
}
