//! The media pipeline over the native codecs: what a receiver decodes is what was announced.
//!
//! The pipeline's own tests run over a fake encoding port. These check the real one behind
//! it: a VP8 keyframe declares the size the transport was told, an H.264 track is an
//! Annex B stream that decodes, and a webcam's JPEG is decoded, sent and shown at its size.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use elementium_app::call::controls::MediaTap;
use elementium_app::call::media_pipeline::MediaPipeline;
use elementium_app::call::native_encoders::NativeCallEncoders;
use elementium_platform::call_media::{FrameSlot, MediaWriter, TrackKind, WriteError};
use elementium_platform::codec::VideoCodec;
use elementium_types::{I420Frame, MjpegFrame, PlaintextMedia, VideoFrame, VideoPicture};

/// How long a first packet may take: a cold encoder on a loaded CI runner.
const FIRST_PACKET: Duration = Duration::from_secs(20);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Records what a transport would be given: each written frame and each announced size.
#[derive(Default)]
struct Recorder {
    written: Mutex<Vec<(TrackKind, Vec<u8>)>>,
    announced: Mutex<Vec<(TrackKind, (u32, u32))>>,
    /// Set: every video track is published as H.264.
    h264: AtomicBool,
}

impl MediaWriter for Recorder {
    fn write(&self, track: TrackKind, media: PlaintextMedia) -> Result<(), WriteError> {
        lock(&self.written).push((track, media.as_bytes().to_vec()));
        Ok(())
    }

    fn announce_video_size(&self, track: TrackKind, width: u32, height: u32) {
        lock(&self.announced).push((track, (width, height)));
    }

    fn take_keyframe_request(&self, _track: TrackKind) -> bool {
        false
    }

    fn video_codec(&self, _track: TrackKind) -> VideoCodec {
        if self.h264.load(Ordering::Relaxed) {
            VideoCodec::H264
        } else {
            VideoCodec::Vp8
        }
    }
}

fn bound(pipeline: &MediaPipeline, h264: bool) -> Arc<Recorder> {
    let recorder = Arc::new(Recorder::default());
    recorder.h264.store(h264, Ordering::Relaxed);
    let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
    pipeline.bind(Some(writer));
    recorder
}

/// The first packet written, waiting up to [`FIRST_PACKET`] for it.
fn first_packet(recorder: &Recorder) -> Option<Vec<u8>> {
    let started = Instant::now();
    while started.elapsed() < FIRST_PACKET {
        if let Some((_, packet)) = lock(&recorder.written).first() {
            return Some(packet.clone());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

/// The size a VP8 keyframe says it is: 14 bits each, after the 3-byte tag and start code.
fn keyframe_size(frame: &[u8]) -> Option<(u32, u32)> {
    let header = frame.get(..10)?;
    (header.get(3..6)? == [0x9d, 0x01, 0x2a]).then_some(())?;
    let field = |at: usize| -> Option<u32> {
        let raw = u16::from_le_bytes(header.get(at..at.checked_add(2)?)?.try_into().ok()?);
        Some(u32::from(raw & 0x3fff))
    };
    Some((field(6)?, field(8)?))
}

fn picture(width: u32, height: u32) -> VideoFrame {
    let len = usize::try_from(width.saturating_mul(height).saturating_mul(4)).unwrap();
    VideoFrame {
        width,
        height,
        data: vec![0x80; len],
        timestamp_us: 0,
    }
}

/// A camera's JPEG of a flat grey picture, 4:2:2 as most webcams send.
fn jpeg(width: u32, height: u32) -> MjpegFrame {
    let rgb =
        vec![0x80_u8; usize::try_from(width.saturating_mul(height).saturating_mul(3)).unwrap()];
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85)
        .encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
        .unwrap();
    MjpegFrame::new(width, height, bytes, 0)
}

/// Waits up to 5 s for the self-view's next picture.
fn next_shown(preview: &FrameSlot) -> Option<VideoPicture> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if let Some(shown) = preview.take_picture() {
            return Some(shown);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

/// The size announced for `track` equals the size its first VP8 keyframe declares.
fn announced_equals_encoded(track: TrackKind, sent: (u32, u32), expected: (u32, u32)) {
    let pipeline = MediaPipeline::start(Arc::new(NativeCallEncoders)).unwrap();
    let recorder = bound(&pipeline, false);
    let sink = match track {
        TrackKind::Screen => pipeline.screen_sink(),
        _ => pipeline.video_sink(),
    };
    sink(picture(sent.0, sent.1).into());
    let first = first_packet(&recorder).unwrap();
    assert_eq!(
        keyframe_size(&first),
        Some(expected),
        "what the encoder declares"
    );
    assert_eq!(
        lock(&recorder.announced).first(),
        Some(&(track, expected)),
        "what the transport was told, before the first frame"
    );
}

#[test]
fn a_camera_keyframe_declares_the_announced_size() {
    announced_equals_encoded(TrackKind::Camera, (320, 240), (320, 240));
}

#[test]
fn a_capped_screen_keyframe_declares_the_capped_size() {
    announced_equals_encoded(TrackKind::Screen, (3440, 1440), (1920, 804));
}

/// A webcam's JPEG is decoded, sent as a VP8 keyframe of its own size, and the self-view
/// gets the decoded pixels.
#[test]
fn a_camera_jpeg_is_sent_and_shown_at_its_own_size() {
    let preview = FrameSlot::default();
    let pipeline = MediaPipeline::start_with_previews(
        Arc::new(NativeCallEncoders),
        Some(preview.clone()),
        None,
    )
    .unwrap();
    let recorder = bound(&pipeline, false);
    pipeline.video_sink()(jpeg(640, 480).into());
    assert_eq!(
        keyframe_size(&first_packet(&recorder).unwrap()),
        Some((640, 480))
    );
    let shown = next_shown(&preview);
    assert!(
        matches!(shown, Some(VideoPicture::I420(ref f)) if (f.width(), f.height()) == (640, 480)),
        "the self-view shows decoded pixels: {shown:?}"
    );
}

/// A truncated JPEG is a failed frame, not a crash, and the next good one is sent.
#[test]
fn a_corrupt_camera_jpeg_is_skipped() {
    let pipeline = MediaPipeline::start(Arc::new(NativeCallEncoders)).unwrap();
    let recorder = bound(&pipeline, false);
    pipeline.video_sink()(MjpegFrame::new(320, 240, vec![0xFF, 0xD8, 0xFF, 0x00, 1, 2], 0).into());
    pipeline.video_sink()(jpeg(320, 240).into());
    assert_eq!(
        keyframe_size(&first_packet(&recorder).unwrap()),
        Some((320, 240))
    );
}

/// A track published as H.264 is sent as H.264 (an Annex B stream that decodes), never as
/// VP8, whichever encoder this machine has.
#[test]
fn a_track_published_as_h264_is_sent_as_h264() {
    let pipeline = MediaPipeline::start(Arc::new(NativeCallEncoders)).unwrap();
    let recorder = bound(&pipeline, true);
    // 320x240 luma, then two 160x120 chroma planes.
    let i420 = I420Frame::from_padded(320, 240, vec![0x80; 115_200], 320, 160, 0).unwrap();
    pipeline.video_sink()(i420.into());
    let first = first_packet(&recorder).unwrap();
    assert!(
        first.starts_with(&[0, 0, 0, 1]) || first.starts_with(&[0, 0, 1]),
        "not an Annex B stream"
    );
    let mut decoder = elementium_codec::h264_codec::H264Decoder::new().unwrap();
    let pictures = elementium_codec::VideoDecoder::decode(
        &mut decoder,
        &PlaintextMedia::from_decrypted(first),
    )
    .unwrap();
    assert_eq!(
        pictures.first().map(|p| (p.width(), p.height())),
        Some((320, 240))
    );
}
