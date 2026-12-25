//! Recording a video for a chat, over a fake camera and microphone (spec 021 B80).
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use support::block_on;
use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::strings::MessageId;
use photon_api::video_recording::FilmSource;
use photon_api::video_recording::FilmingState;
use photon_api::video_recording::VideoRecording;
use photon_api::video_recording::VideoRecordingApi as _;
use photon_core::FakeCore;
use photon_core::device_check::CheckDevices;
use photon_platform::BoxFuture;
use photon_platform::capture::CaptureHandle;
use photon_platform::capture::VideoFrameSink;
use photon_platform::devices::AudioDeviceError;
use photon_platform::devices::CameraBackend;
use photon_platform::devices::CameraCaps;
use photon_platform::devices::CameraError;
use photon_platform::fake::FakeAudioDevices;
use photon_platform::fake::FakeCallEncoders;
use photon_platform::fake::FakeCamera;
use photon_platform::fake::FakeScreenCapture;
use photon_platform::screen::PickError;
use photon_types::I420Frame;
use photon_types::MediaDevice;
use support::fake_client;
use support::fake_core;
use support::lock_photon;

/// A camera that sees what the test shows it.
#[derive(Default)]
struct Camera {
    fake: FakeCamera,
    sink: Mutex<Option<VideoFrameSink>>,
    open: Arc<AtomicUsize>,
}

struct Shared(Arc<Camera>);

impl CameraBackend for Shared {
    fn capabilities(&self) -> CameraCaps {
        self.0.fake.capabilities()
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, CameraError>> {
        self.0.fake.list()
    }

    fn start(
        &self,
        _device_id: Option<String>,
        sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, CameraError>> {
        // Refuses when the test says so.
        let asked = self.0.fake.start(None, Arc::new(|_| {}));
        Box::pin(async move {
            drop(asked.await?);
            *self.0.sink.lock().expect("not poisoned") = Some(sink);
            let open = Arc::clone(&self.0.open);
            open.fetch_add(1, Ordering::SeqCst);
            Ok(CaptureHandle::new(move || {
                open.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            }))
        })
    }
}

struct World {
    core: FakeCore,
    camera: Arc<Camera>,
}

impl World {
    fn new(audio: FakeAudioDevices) -> Self {
        let core = fake_core(&fake_client());
        assert!(!core.records_video(FilmSource::Camera), "no camera yet");
        let camera = Arc::new(Camera::default());
        core.device_checks().use_devices(CheckDevices {
            audio: Arc::new(audio),
            camera: Arc::new(Shared(Arc::clone(&camera))),
            encoders: Arc::new(FakeCallEncoders::without_h264()),
        });
        assert!(core.records_video(FilmSource::Camera));
        Self { core, camera }
    }

    fn record(&self, room: &str) {
        block_on(self.core.record_video(&draft(room), FilmSource::Camera));
    }

    fn seen(&self) -> Option<VideoRecording> {
        self.core.video_recording().snapshot().as_ref().clone()
    }

    fn state(&self) -> Option<FilmingState> {
        self.seen().map(|seen| seen.state)
    }

    fn cameras_open(&self) -> usize {
        self.camera.open.load(Ordering::SeqCst)
    }

    /// The camera sees `count` pictures, 40 ms apart.
    fn see(&self, count: u32) {
        let sink = self.camera.sink.lock().expect("not poisoned").clone();
        let sink = sink.expect("the camera is open");
        for _ in 0..count {
            let grey = vec![128; 1_920 * 1_080];
            let chroma = vec![128; 960 * 540];
            let picture = I420Frame::from_planes(1_920, 1_080, &grey, &chroma, &chroma, 0);
            sink(picture.expect("a picture").into());
            std::thread::sleep(Duration::from_millis(40));
        }
    }
}

fn draft(room: &str) -> DraftId {
    DraftId::Composer(RoomId::new(room))
}

const ROOM: &str = "!film:example.org";
const ELSE: &str = "!else:example.org";

#[test]
fn what_the_camera_sees_becomes_a_video_file_for_the_draft() {
    let world = World::new(FakeAudioDevices::default());
    world.record(ROOM);
    assert_eq!(world.state(), Some(FilmingState::Recording));
    assert_eq!(world.cameras_open(), 1);
    world.see(5);
    let (to, video) = block_on(world.core.finish_video()).expect("a video");
    assert_eq!(to, draft(ROOM));
    assert_eq!(&*video.filename, "Video message.webm");
    assert!(video.bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]), "a WebM file");
    assert!(
        video.bytes.windows(17).any(|at| at.starts_with(&[0xb0, 1]) && at.ends_with(&[5, 0])),
        "made smaller, to 1280 across"
    );
    assert_eq!(world.seen(), None);
    assert_eq!(world.cameras_open(), 0);
}

#[test]
fn nothing_is_left_of_one_that_is_discarded() {
    let world = World::new(FakeAudioDevices::default());
    world.record(ROOM);
    world.see(1);
    world.core.discard_video();
    assert_eq!(world.seen(), None);
    assert_eq!(world.cameras_open(), 0);
    assert!(block_on(world.core.finish_video()).is_none());
}

#[test]
fn one_that_is_stopped_waits_with_the_camera_off() {
    let world = World::new(FakeAudioDevices::default());
    world.record(ROOM);
    world.see(3);
    world.core.stop_video();
    assert_eq!(world.state(), Some(FilmingState::Ended));
    assert_eq!(world.cameras_open(), 0);
    let (to, _) = block_on(world.core.finish_video()).expect("it was kept");
    assert_eq!(to, draft(ROOM));
}

#[test]
fn a_new_one_takes_the_place_of_the_last() {
    let world = World::new(FakeAudioDevices::default());
    world.record(ROOM);
    world.record(ELSE);
    assert_eq!(world.cameras_open(), 1, "one camera, not two");
    world.see(1);
    let (to, _) = block_on(world.core.finish_video()).expect("a video");
    assert_eq!(to, draft(ELSE));
}

#[test]
fn a_camera_that_gives_no_picture_is_not_a_video() {
    let world = World::new(FakeAudioDevices::default());
    world.record(ROOM);
    assert!(block_on(world.core.finish_video()).is_none());
    let failed = FilmingState::Failed(MessageId::CameraDidNotStart);
    assert_eq!(world.state(), Some(failed));
}

#[test]
fn a_camera_that_is_refused_says_why() {
    let world = World::new(FakeAudioDevices::default());
    world.camera.fake.start.set(CameraError::PermissionDenied);
    world.record(ROOM);
    assert!(matches!(world.state(), Some(FilmingState::Failed(_))));
    assert_eq!(world.cameras_open(), 0);
}

#[test]
fn without_a_microphone_the_video_has_no_sound() {
    let audio = FakeAudioDevices::default();
    audio.capture.set(AudioDeviceError::PermissionDenied);
    let world = World::new(audio);
    world.record(ROOM);
    let seen = world.seen().expect("it records");
    assert_eq!(seen.state, FilmingState::Recording);
    assert_eq!(seen.no_sound, Some(MessageId::MicrophoneNotAllowed));
}

#[test]
fn it_says_how_long_it_is_by_now() {
    let world = World::new(FakeAudioDevices::default());
    world.record(ROOM);
    world.see(28);
    let start = Instant::now();
    while world.seen().is_some_and(|seen| seen.length.is_zero()) {
        assert!(start.elapsed() < Duration::from_secs(5), "never told");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(world.seen().map(|seen| seen.length), Some(Duration::from_secs(1)));
}

#[test]
fn a_still_screen_becomes_a_video_that_lasts() {
    let world = World::new(FakeAudioDevices::default());
    assert!(!world.core.records_video(FilmSource::Screen), "none to capture");
    world.core.use_screen_recording(Arc::new(FakeScreenCapture::default()));
    assert!(world.core.records_video(FilmSource::Screen));
    block_on(world.core.record_video(&draft(ROOM), FilmSource::Screen));
    assert_eq!(world.state(), Some(FilmingState::Recording));
    assert_eq!(world.cameras_open(), 0, "the camera has no part in it");
    let start = Instant::now();
    // The fake shows one picture and no other.
    while world.seen().is_some_and(|seen| seen.length.is_zero()) {
        assert!(start.elapsed() < Duration::from_secs(5), "it does not last");
        std::thread::sleep(Duration::from_millis(5));
    }
    let (to, _) = block_on(world.core.finish_video()).expect("a video");
    assert_eq!(to, draft(ROOM));
}

#[test]
fn picking_no_screen_leaves_nothing() {
    let world = World::new(FakeAudioDevices::default());
    let screen = FakeScreenCapture::default();
    screen.pick.set(PickError::Cancelled);
    world.core.use_screen_recording(Arc::new(screen));
    block_on(world.core.record_video(&draft(ROOM), FilmSource::Screen));
    assert_eq!(world.seen(), None);
}

#[test]
fn a_screen_that_is_refused_is_said_to_be() {
    let world = World::new(FakeAudioDevices::default());
    let screen = FakeScreenCapture::default();
    screen.pick.set(PickError::PermissionDenied);
    world.core.use_screen_recording(Arc::new(screen));
    block_on(world.core.record_video(&draft(ROOM), FilmSource::Screen));
    assert_eq!(world.state(), Some(FilmingState::NoScreen));
}

#[test]
fn locking_photon_stops_the_camera_and_keeps_the_video() {
    let world = World::new(FakeAudioDevices::default());
    world.record(ROOM);
    world.see(3);
    lock_photon(&world.core);
    assert_eq!(world.cameras_open(), 0);
    assert_eq!(world.state(), Some(FilmingState::Ended));
    assert!(block_on(world.core.finish_video()).is_some(), "it was kept");
}
