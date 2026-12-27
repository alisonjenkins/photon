//! The camera is sent in the sizes that somebody receives, and in no other.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic_in_result_fn)]

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

use photon_core::call::controls::MediaTap as _;
use photon_core::call::media_pipeline::MediaPipeline;
use photon_platform::call_media::MediaWriter;
use photon_platform::call_media::SentSize;
use photon_platform::call_media::TrackKind;
use photon_platform::call_media::WriteError;
use photon_platform::fake::FakeCallEncoders;
use photon_platform::fake::FakeVideoPacket;
use photon_types::I420Frame;
use photon_types::PlaintextMedia;
use photon_types::VideoPicture;

const FULL: (u32, u32) = (1280, 720);
const HALF: (u32, u32) = (640, 360);
const QUARTER: (u32, u32) = (320, 180);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A transport that says which sizes are received, and keeps what it is given.
struct Sfu {
    wanted: Mutex<Vec<SentSize>>,
    asks: Mutex<Vec<SentSize>>,
    sent: Mutex<VecDeque<(SentSize, FakeVideoPacket)>>,
}

impl Sfu {
    fn new(wanted: &[SentSize]) -> Arc<Self> {
        Arc::new(Self {
            wanted: Mutex::new(wanted.to_vec()),
            asks: Mutex::default(),
            sent: Mutex::default(),
        })
    }

    fn received(&self, wanted: &[SentSize]) {
        *lock(&self.wanted) = wanted.to_vec();
    }

    fn keep(&self, size: SentSize, media: &PlaintextMedia) {
        let packet = FakeVideoPacket::parse(media.as_bytes()).expect("a video packet");
        lock(&self.sent).push_back((size, packet));
    }
}

impl MediaWriter for Sfu {
    fn write(&self, track: TrackKind, media: PlaintextMedia) -> Result<(), WriteError> {
        assert_eq!(track, TrackKind::Camera);
        self.keep(SentSize::Full, &media);
        Ok(())
    }

    fn write_smaller(
        &self,
        track: TrackKind,
        size: SentSize,
        media: PlaintextMedia,
    ) -> Result<(), WriteError> {
        assert_eq!(track, TrackKind::Camera);
        self.keep(size, &media);
        Ok(())
    }

    fn wants(&self, _track: TrackKind, size: SentSize) -> bool {
        lock(&self.wanted).contains(&size)
    }

    fn take_smaller_keyframe_request(&self, _track: TrackKind, size: SentSize) -> bool {
        let mut asks = lock(&self.asks);
        let before = asks.len();
        asks.retain(|ask| *ask != size);
        asks.len() != before
    }
}

struct Sender {
    pipeline: MediaPipeline,
    sfu: Arc<Sfu>,
}

impl Sender {
    fn new(encoders: FakeCallEncoders, sfu: &Arc<Sfu>) -> Self {
        let pipeline = MediaPipeline::start(Arc::new(encoders)).expect("the workers start");
        pipeline.bind(Some(Arc::<Sfu>::clone(sfu)));
        Self {
            pipeline,
            sfu: Arc::clone(sfu),
        }
    }

    /// What goes out for one picture of the camera, once `count` packets have.
    fn picture(
        &self,
        picture: impl Into<VideoPicture>,
        count: usize,
    ) -> Vec<(SentSize, (u32, u32), bool)> {
        lock(&self.sfu.sent).clear();
        (self.pipeline.video_sink())(picture.into());
        self.packets(count)
    }

    fn packets(&self, count: usize) -> Vec<(SentSize, (u32, u32), bool)> {
        let began = Instant::now();
        let patience = Duration::from_secs(5);
        while lock(&self.sfu.sent).len() < count && began.elapsed() < patience {
            std::thread::sleep(Duration::from_millis(1));
        }
        // Long enough for one that should not come.
        std::thread::sleep(Duration::from_millis(20));
        lock(&self.sfu.sent)
            .drain(..)
            .map(|(size, packet)| (size, (packet.width, packet.height), packet.keyframe))
            .collect()
    }
}

fn grey() -> I420Frame {
    let (luma, chroma) = (vec![128; 1280 * 720], vec![128; 640 * 360]);
    I420Frame::from_planes(FULL.0, FULL.1, &luma, &chroma, &chroma, 0).expect("a picture")
}

#[test]
fn each_size_is_sent_while_somebody_receives_it_and_starts_with_a_keyframe() {
    let sfu = Sfu::new(&[SentSize::Full]);
    let sender = Sender::new(FakeCallEncoders::new(), &sfu);
    assert_eq!(sender.picture(grey(), 1), [(SentSize::Full, FULL, true)]);

    sfu.received(&SentSize::ALL);
    assert_eq!(
        sender.picture(grey(), 3),
        [
            (SentSize::Full, FULL, false),
            (SentSize::Half, HALF, true),
            (SentSize::Quarter, QUARTER, true),
        ]
    );

    sfu.received(&[SentSize::Quarter]);
    assert_eq!(
        sender.picture(grey(), 1),
        [(SentSize::Quarter, QUARTER, false)]
    );

    sfu.received(&[SentSize::Full, SentSize::Half]);
    assert_eq!(
        sender.picture(grey(), 2),
        [(SentSize::Full, FULL, true), (SentSize::Half, HALF, true),],
        "whoever receives them anew has no picture to build on"
    );

    sfu.received(&[]);
    assert_eq!(sender.picture(grey(), 0), []);
}

#[test]
fn a_keyframe_is_sent_in_the_size_it_was_asked_for_even_if_the_camera_stalls() {
    let sfu = Sfu::new(&SentSize::ALL);
    let sender = Sender::new(FakeCallEncoders::new(), &sfu);
    assert_eq!(sender.picture(grey(), 3).len(), 3);

    // The second ask comes long before a keyframe would be sent unasked.
    for _ in 0..2 {
        // Longer than the least time between two keyframes.
        std::thread::sleep(Duration::from_millis(600));
        lock(&sfu.asks).push(SentSize::Quarter);
        assert_eq!(sender.packets(1), [(SentSize::Quarter, QUARTER, true)]);
    }
}

#[test]
fn a_jpeg_that_the_gpu_takes_whole_is_sent_in_the_smaller_sizes_too() {
    let sfu = Sfu::new(&SentSize::ALL);
    let encoders = FakeCallEncoders::with_gpu_jpeg();
    let sender = Sender::new(encoders.clone(), &sfu);
    let jpeg = || FakeCallEncoders::jpeg(FULL.0, FULL.1);

    let sizes = |sent: Vec<(SentSize, (u32, u32), bool)>| {
        sent.into_iter()
            .map(|(_, size, _)| size)
            .collect::<Vec<_>>()
    };
    assert_eq!(sizes(sender.picture(jpeg(), 3)), [FULL, HALF, QUARTER]);
    sfu.received(&[SentSize::Half]);
    assert_eq!(sizes(sender.picture(jpeg(), 1)), [HALF]);
    assert_eq!(encoders.decodes(), 0, "the GPU's pixels are used");
}

#[test]
fn the_full_size_stands_in_for_one_that_cannot_be_encoded() {
    let sfu = Sfu::new(&[SentSize::Quarter]);
    let sender = Sender::new(FakeCallEncoders::new().no_narrower_than(400), &sfu);
    assert_eq!(
        sender.picture(grey(), 0),
        [],
        "nothing tells before the first picture"
    );
    assert_eq!(sender.picture(grey(), 1), [(SentSize::Full, FULL, true)]);
}

#[test]
fn a_jpeg_is_not_decoded_for_smaller_sizes_nobody_receives() {
    let sfu = Sfu::new(&[SentSize::Full]);
    let encoders = FakeCallEncoders::with_unreadable_gpu_jpeg();
    let sender = Sender::new(encoders.clone(), &sfu);
    let sent = sender.picture(FakeCallEncoders::jpeg(FULL.0, FULL.1), 1);
    assert_eq!(sent, [(SentSize::Full, FULL, true)]);
    assert_eq!(encoders.decodes(), 0);
}
