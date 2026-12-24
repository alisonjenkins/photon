//! Checking the devices before a call: what the check shows, that it lets go of the devices,
//! and that the call starts with what was picked.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic, clippy::unwrap_used)]

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use photon_api::calls::{CallApi as _, DeviceKind};
use photon_api::device_check::{CheckedDevice, DeviceCheckApi as _, DeviceCheckVm, is_preview};
use photon_api::frames::{
    CpuPicture, FrameSink, FrameTarget, GpuFrame, GpuImport, GpuRefusal,
};
use photon_api::ringing::CallKind;
use photon_api::session::{Session, SessionApi as _, SignedIn};
use photon_api::settings::{Control, Edit, SettingsApi as _};
use photon_api::strings::MessageId;
use photon_api::RoomId;
use photon_core::device_check::CheckDevices;
use photon_core::{FakeCore, FakePort};
use photon_platform::BoxFuture;
use photon_platform::capture::{AudioFrameSink, CaptureHandle, VideoFrameSink};
use photon_platform::devices::{
    AudioDeviceError, AudioDevices, AudioDevicesCaps, AudioPlayback, CameraBackend, CameraCaps,
    CameraError,
};
use photon_platform::fake::{FakeAudioDevices, FakeCallEncoders, FakeCamera};
use photon_types::{AudioFrame, MediaDevice};
use support::{block_on, settle, signed_in_call_core};

const ROOM: &str = "!room:example.org";

/// The platform's fake devices, with what was opened and how many are open now.
#[derive(Default)]
struct Devices {
    audio: FakeAudioDevices,
    camera: FakeCamera,
    opened: Mutex<Vec<String>>,
    microphones_open: Arc<AtomicUsize>,
    cameras_open: Arc<AtomicUsize>,
    microphone: Mutex<Option<AudioFrameSink>>,
}

impl Devices {
    fn opened(&self) -> Vec<String> {
        std::mem::take(&mut self.opened.lock().unwrap())
    }

    fn open_now(&self) -> (usize, usize) {
        (
            self.microphones_open.load(Ordering::SeqCst),
            self.cameras_open.load(Ordering::SeqCst),
        )
    }

    /// The open microphone hears `sample` for a tenth of a second.
    fn hears(&self, sample: f32) {
        let sink = self.microphone.lock().unwrap().clone();
        sink.expect("a microphone was opened")(AudioFrame {
            sample_rate: 48_000,
            channels: 1,
            data: vec![sample; 4_800],
            timestamp_us: 0,
        });
    }
}

/// A handle that counts itself in `open` until it is dropped.
fn counted(open: &Arc<AtomicUsize>, handle: CaptureHandle) -> CaptureHandle {
    let open = Arc::clone(open);
    open.fetch_add(1, Ordering::SeqCst);
    CaptureHandle::new(move || {
        open.fetch_sub(1, Ordering::SeqCst);
        handle.stop()
    })
}

struct Audio(Arc<Devices>);

impl AudioDevices for Audio {
    fn capabilities(&self) -> AudioDevicesCaps {
        self.0.audio.capabilities()
    }

    fn list_inputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        self.0.audio.list_inputs()
    }

    fn list_outputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        self.0.audio.list_outputs()
    }

    fn start_capture(
        &self,
        device_id: Option<String>,
        sink: AudioFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, AudioDeviceError>> {
        let name = device_id.as_deref().unwrap_or("default");
        self.0.opened.lock().unwrap().push(format!("mic {name}"));
        *self.0.microphone.lock().unwrap() = Some(Arc::clone(&sink));
        let opening = self.0.audio.start_capture(device_id, sink);
        Box::pin(async move { Ok(counted(&self.0.microphones_open, opening.await?)) })
    }

    fn start_playback(
        &self,
        device_id: Option<String>,
    ) -> BoxFuture<'_, Result<AudioPlayback, AudioDeviceError>> {
        self.0.audio.start_playback(device_id)
    }
}

struct Camera(Arc<Devices>);

impl CameraBackend for Camera {
    fn capabilities(&self) -> CameraCaps {
        self.0.camera.capabilities()
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, CameraError>> {
        self.0.camera.list()
    }

    fn start(
        &self,
        device_id: Option<String>,
        sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, CameraError>> {
        let name = device_id.as_deref().unwrap_or("default");
        self.0.opened.lock().unwrap().push(format!("camera {name}"));
        let opening = self.0.camera.start(device_id, sink);
        Box::pin(async move { Ok(counted(&self.0.cameras_open, opening.await?)) })
    }
}

struct World {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
    devices: Arc<Devices>,
}

impl World {
    fn new() -> Self {
        let (core, port, session) = signed_in_call_core();
        let devices = Arc::new(Devices::default());
        core.device_checks().use_devices(CheckDevices {
            audio: Arc::new(Audio(Arc::clone(&devices))),
            camera: Arc::new(Camera(Arc::clone(&devices))),
            encoders: Arc::new(FakeCallEncoders::new()),
        });
        Self {
            core,
            port,
            session,
            devices,
        }
    }

    /// Open the check and let it open the devices.
    fn checking() -> Self {
        let world = Self::new();
        assert!(world.core.open_device_check(&RoomId::new(ROOM), CallKind::Video));
        settle();
        world
    }

    fn check(&self) -> DeviceCheckVm {
        let shown = self.core.device_check().snapshot();
        DeviceCheckVm::clone(shown.as_ref().as_ref().expect("the check is open"))
    }

    fn join(&self) {
        let joined =
            self.core
                .join(&self.session, self.core.idle_call(), RoomId::new(ROOM), CallKind::Video);
        assert!(block_on(joined).is_ok());
    }

    /// The "Check devices before joining" switch on the calls page.
    fn switch(&self) -> Option<bool> {
        let shown = self.core.settings().snapshot();
        let rows = shown.pages.iter().flat_map(|page| page.rows.iter());
        rows.filter(|row| row.id == "device_check")
            .find_map(|row| match row.control {
                Control::Toggle(on) => Some(on),
                _ => None,
            })
    }
}

/// Remembers whether the preview is on screen.
#[derive(Default)]
struct Screen {
    pictures: usize,
    cleared: usize,
}

impl FrameSink for Screen {
    type Gpu = ();

    fn show_picture(&mut self, target: &FrameTarget, _: CpuPicture) {
        assert!(is_preview(target));
        self.pictures = self.pictures.saturating_add(1);
    }

    fn show_gpu_frame(&mut self, _: &FrameTarget, _: GpuFrame) -> GpuImport {
        GpuImport::Refused(GpuRefusal::NotOnThisPlatform)
    }

    fn clear(&mut self, target: &FrameTarget) {
        assert!(is_preview(target));
        self.cleared = self.cleared.saturating_add(1);
    }
}

#[test]
fn a_platform_without_devices_to_check_joins_at_once() {
    let (core, _port, _session) = signed_in_call_core();
    assert!(!core.open_device_check(&RoomId::new(ROOM), CallKind::Video));
    assert!(core.device_check().snapshot().is_none());
}

#[test]
fn the_check_opens_both_defaults_and_lists_what_there_is() {
    let world = World::checking();
    let check = world.check();
    assert_eq!(check.room, RoomId::new(ROOM));
    assert_eq!(world.devices.opened(), ["mic default", "camera default"]);
    assert_eq!(check.microphone_state, CheckedDevice::On);
    assert_eq!(check.camera_state, CheckedDevice::On);
    assert_eq!(&*check.microphones[0].label, "Fake microphone");
    assert_eq!(&*check.cameras[0].label, "Fake camera");
}

#[test]
fn the_level_follows_the_microphone_until_it_is_off() {
    let world = World::checking();
    world.devices.hears(1.0);
    assert_eq!(world.check().level, 100);
    world.devices.hears(0.0);
    assert_eq!(world.check().level, 0);

    world.devices.hears(1.0);
    world.core.turn_checked_device(DeviceKind::Microphone, false);
    // A last sound that was on its way does not move the bar of a microphone that is off.
    world.devices.hears(1.0);
    assert_eq!(world.check().level, 0);
    settle();
    assert_eq!(world.devices.open_now(), (0, 1));
    assert_eq!(world.check().microphone_state, CheckedDevice::Off);
}

#[test]
fn the_camera_is_seen_and_its_picture_goes_with_it() {
    let world = World::checking();
    let mut screen = Screen::default();
    for _ in 0..500 {
        world.core.show_frames(&mut screen);
        if screen.pictures > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!((screen.pictures, screen.cleared), (1, 0));

    world.core.turn_checked_device(DeviceKind::Camera, false);
    world.core.show_frames(&mut screen);
    world.core.show_frames(&mut screen);
    assert_eq!((screen.pictures, screen.cleared), (1, 1));
}

#[test]
fn a_device_that_does_not_open_says_why_and_leaves_the_other_running() {
    let world = World::new();
    world.devices.camera.start.set(CameraError::PermissionDenied);
    assert!(world.core.open_device_check(&RoomId::new(ROOM), CallKind::Video));
    settle();
    let check = world.check();
    assert_eq!(
        check.camera_state,
        CheckedDevice::Failed(MessageId::CameraNotAllowed)
    );
    assert_eq!(check.microphone_state, CheckedDevice::On);
}

#[test]
fn another_device_replaces_the_one_that_ran() {
    let world = World::checking();
    world.devices.opened();
    world
        .core
        .choose_checked_device(DeviceKind::Microphone, Some("fake-mic".into()));
    assert_eq!(world.check().microphone_state, CheckedDevice::Starting);
    settle();
    assert_eq!(world.devices.opened(), ["mic fake-mic"]);
    assert_eq!(world.devices.open_now(), (1, 1));
    assert_eq!(world.check().microphone.as_deref(), Some("fake-mic"));
}

#[test]
fn a_device_picked_while_off_stays_off_until_it_is_turned_on() {
    let world = World::checking();
    world.core.turn_checked_device(DeviceKind::Camera, false);
    settle();
    world.devices.opened();
    world
        .core
        .choose_checked_device(DeviceKind::Camera, Some("fake-cam".into()));
    settle();
    assert!(world.devices.opened().is_empty());
    world.core.turn_checked_device(DeviceKind::Camera, true);
    settle();
    assert_eq!(world.devices.opened(), ["camera fake-cam"]);
}

#[test]
fn closing_the_check_lets_go_of_both_devices() {
    let world = World::checking();
    assert_eq!(world.devices.open_now(), (1, 1));
    world.core.close_device_check();
    settle();
    assert!(world.core.device_check().snapshot().is_none());
    assert_eq!(world.devices.open_now(), (0, 0));

    assert!(world.core.open_device_check(&RoomId::new(ROOM), CallKind::Video));
    settle();
    assert_eq!(world.devices.open_now(), (1, 1), "it opens again");
}

#[test]
fn signing_out_closes_the_check() {
    let World {
        core,
        session,
        devices,
        port: _port,
    } = World::checking();
    let _ended = block_on(core.sign_out(session));
    settle();
    assert!(core.device_check().snapshot().is_none());
    assert_eq!(devices.open_now(), (0, 0));
}

#[test]
fn the_call_starts_with_what_was_picked_after_the_check_let_go() {
    let world = World::checking();
    world
        .core
        .choose_checked_device(DeviceKind::Camera, Some("fake-cam".into()));
    world.core.turn_checked_device(DeviceKind::Microphone, false);
    world.join();

    assert_eq!(world.devices.open_now(), (0, 0));
    assert!(world.core.device_check().snapshot().is_none());
    let start = world.core.calls().call_start();
    assert_eq!(start.camera.as_deref(), Some("fake-cam"));
    assert_eq!(start.microphone, None);
    assert!(start.camera_on);
    assert!(!start.microphone_on);
    assert!(world.core.call().snapshot().mute.microphone_muted);
}

#[test]
fn a_mute_in_the_check_holds_for_the_next_calls_too() {
    let world = World::checking();
    world.core.turn_checked_device(DeviceKind::Microphone, false);
    let joined = world.core.join(
        &world.session,
        world.core.idle_call(),
        RoomId::new("!other:example.org"), CallKind::Video
    );
    assert!(block_on(joined).is_ok());
    let start = world.core.calls().call_start();
    assert!(!start.microphone_on && start.camera_on);
    assert_eq!(world.devices.open_now(), (0, 0));
}

#[test]
fn the_next_check_opens_only_what_was_left_on() {
    let world = World::checking();
    world.core.turn_checked_device(DeviceKind::Microphone, false);
    world.core.turn_checked_device(DeviceKind::Camera, false);
    world.core.close_device_check();
    settle();
    world.devices.opened();

    assert!(world.core.open_device_check(&RoomId::new(ROOM), CallKind::Video));
    settle();
    let check = world.check();
    assert_eq!(check.microphone_state, CheckedDevice::Off);
    assert_eq!(check.camera_state, CheckedDevice::Off);
    assert!(world.devices.opened().is_empty());

    world.core.turn_checked_device(DeviceKind::Microphone, true);
    settle();
    assert_eq!(world.devices.opened(), ["mic default"]);
}

#[test]
fn a_camera_turned_on_in_a_voice_call_is_for_that_call_alone() {
    let world = World::checking();
    world.core.turn_checked_device(DeviceKind::Camera, false);
    world.core.close_device_check();
    assert!(world.core.open_device_check(&RoomId::new(ROOM), CallKind::Voice));
    world.core.turn_checked_device(DeviceKind::Camera, true);
    world.core.close_device_check();
    settle();

    assert!(world.core.open_device_check(&RoomId::new(ROOM), CallKind::Video));
    assert_eq!(world.check().camera_state, CheckedDevice::Off);
}

#[test]
fn the_settings_say_what_calls_start_with() {
    let (core, _port, session) = signed_in_call_core();
    let turn_off = |row: &str| {
        core.edit_setting("calls", row, Edit::Toggle(false))
            .expect("the calls page has the row");
    };
    turn_off("microphone_on");
    turn_off("camera_on");
    let joined = core.join(
        &session,
        core.idle_call(),
        RoomId::new(ROOM),
        CallKind::Video,
    );
    assert!(block_on(joined).is_ok());
    let start = core.calls().call_start();
    assert!(!start.microphone_on && !start.camera_on);
    assert_eq!(start.kind, CallKind::Video);
}

#[test]
fn a_picked_device_holds_for_the_next_check_unless_it_is_away() {
    let world = World::checking();
    for (kind, id) in [
        (DeviceKind::Microphone, "fake-mic"),
        (DeviceKind::Camera, "unplugged"),
    ] {
        world.core.choose_checked_device(kind, Some(id.into()));
    }
    world.core.close_device_check();
    settle();
    world.devices.opened();

    assert!(world.core.open_device_check(&RoomId::new(ROOM), CallKind::Video));
    settle();
    assert_eq!(world.devices.opened(), ["mic fake-mic", "camera default"]);
    let check = world.check();
    assert_eq!(check.microphone.as_deref(), Some("fake-mic"));
    assert_eq!(check.camera, None);
}

#[test]
fn a_skipped_check_stays_away_until_the_settings_bring_it_back() {
    let world = World::new();
    assert_eq!(world.switch(), Some(true));
    world.core.skip_device_check(true);
    assert_eq!(world.switch(), Some(false));
    assert!(!world.core.open_device_check(&RoomId::new(ROOM), CallKind::Video));
    assert!(world.core.device_check().snapshot().is_none());

    world
        .core
        .edit_setting("calls", "device_check", Edit::Toggle(true))
        .expect("the switch is offered");
    assert!(world.core.open_device_check(&RoomId::new(ROOM), CallKind::Video));
}

#[test]
fn no_check_opens_while_a_call_runs() {
    let world = World::new();
    world.join();
    assert!(!world.core.open_device_check(&RoomId::new(ROOM), CallKind::Video));
    assert_eq!(world.port.call_commands().len(), 1);
}

#[test]
fn a_voice_call_leaves_the_camera_closed_until_it_is_turned_on() {
    let world = World::new();
    assert!(
        world
            .core
            .open_device_check(&RoomId::new(ROOM), CallKind::Voice)
    );
    settle();
    assert_eq!(world.devices.opened(), ["mic default"]);
    let check = world.check();
    assert_eq!(check.kind, CallKind::Voice);
    assert_eq!(check.camera_state, CheckedDevice::Off);
    assert!(!check.cameras.is_empty(), "a camera can still be picked");

    // Turning it on makes it a video call, for the others too.
    world.core.turn_checked_device(DeviceKind::Camera, true);
    settle();
    assert_eq!(world.devices.opened(), ["camera default"]);
    let joined = world.core.join(
        &world.session,
        world.core.idle_call(),
        RoomId::new(ROOM),
        CallKind::Voice,
    );
    assert!(block_on(joined).is_ok());
    let start = world.core.calls().call_start();
    assert_eq!((start.kind, start.camera_on), (CallKind::Video, true));
    assert_eq!(start.intent(), "video");
}
