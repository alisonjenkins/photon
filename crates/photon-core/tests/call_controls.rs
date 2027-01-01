//! In-call controls against the platform fakes: mute, camera, device change and leave, driven
//! by `CallControlRequest` through the real `CallControls` and `CallSession`. No real microphone
//! or camera is ever opened.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use photon_matrixrtc::membership_send::SendError;
use photon_matrixrtc::sfu_grant::{
    GrantRequest, Jwt, SfuGrant as GrantReply, SfuGrantError, SfuGrantProvider,
};
use photon_platform::call_media::{
    CallMediaBackend, CallMediaCaps, ConnectError, MediaSession, SessionError, SfuGrant, TrackKind,
};
use photon_platform::capture::{AudioFrameSink, CaptureEnd, CaptureHandle, VideoFrameSink};
use photon_platform::devices::{
    AudioDeviceError, AudioDevices, AudioDevicesCaps, AudioPlayback, CameraBackend, CameraCaps,
    CameraError,
};
use photon_platform::fake::{FakeAudioDevices, FakeCallMedia, FakeCamera};
use photon_platform::{AudioScope, BoxFuture, MaybeSend};
use photon_types::{AudioFrame, MediaDevice};
use photon_api::strings::MessageId;
use photon_api::voice::Encoding;
use photon_core::call::controls::{
    CallControlRequest, CallControls, ControlsError, ControlsStatus, ShareChange, ShareControl,
    ShareState,
};
use photon_core::call::session::{CallSession, CallSessionConfig, LeaveReport, MembershipPort};
use photon_core::call::state::{CallState, ReconnectPolicy};
use photon_core::voice::{MicVoice, VoiceControl};

const NOW: Duration = Duration::ZERO;

/// What the spy devices saw. A capture is live while it was started and not yet stopped.
#[derive(Default)]
struct Log {
    /// Where the microphone opened last puts its frames.
    mic_sink: Mutex<Option<AudioFrameSink>>,
    mic_started: Mutex<Vec<Option<String>>>,
    camera_started: Mutex<Vec<Option<String>>>,
    /// Ends the camera opened last, as a system that takes it away does.
    camera_end: Mutex<CaptureEnd>,
    mic_stopped: AtomicUsize,
    camera_stopped: AtomicUsize,
    audio_frames: AtomicUsize,
    video_frames: AtomicUsize,
}

impl Log {
    fn mic_live(&self) -> usize {
        self.mic_started.lock().unwrap().len() - self.mic_stopped.load(Ordering::SeqCst)
    }

    fn camera_live(&self) -> usize {
        self.camera_started.lock().unwrap().len() - self.camera_stopped.load(Ordering::SeqCst)
    }

    fn mic_devices(&self) -> Vec<Option<String>> {
        self.mic_started.lock().unwrap().clone()
    }

    fn camera_devices(&self) -> Vec<Option<String>> {
        self.camera_started.lock().unwrap().clone()
    }
}

/// The platform fake, recording each start and each stop of its captures.
struct SpyAudio {
    fake: Arc<FakeAudioDevices>,
    log: Arc<Log>,
}

impl AudioDevices for SpyAudio {
    fn capabilities(&self) -> AudioDevicesCaps {
        self.fake.capabilities()
    }

    fn list_inputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        self.fake.list_inputs()
    }

    fn list_outputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        self.fake.list_outputs()
    }

    fn start_capture(
        &self,
        device_id: Option<String>,
        sink: AudioFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, AudioDeviceError>> {
        let log = Arc::clone(&self.log);
        *log.mic_sink.lock().unwrap() = Some(Arc::clone(&sink));
        let starting = self.fake.start_capture(device_id.clone(), sink);
        Box::pin(async move {
            let handle = starting.await?;
            log.mic_started.lock().unwrap().push(device_id);
            Ok(CaptureHandle::new(move || {
                log.mic_stopped.fetch_add(1, Ordering::SeqCst);
                handle.stop()
            }))
        })
    }

    fn start_playback(
        &self,
        device_id: Option<String>,
    ) -> BoxFuture<'_, Result<AudioPlayback, AudioDeviceError>> {
        self.fake.start_playback(device_id)
    }
}

struct SpyCamera {
    fake: Arc<FakeCamera>,
    log: Arc<Log>,
}

impl CameraBackend for SpyCamera {
    fn capabilities(&self) -> CameraCaps {
        self.fake.capabilities()
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, CameraError>> {
        self.fake.list()
    }

    fn start(
        &self,
        device_id: Option<String>,
        sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, CameraError>> {
        let log = Arc::clone(&self.log);
        let starting = self.fake.start(device_id.clone(), sink);
        Box::pin(async move {
            let handle = starting.await?;
            log.camera_started.lock().unwrap().push(device_id);
            let end = CaptureEnd::default();
            *log.camera_end.lock().unwrap() = end.clone();
            let handle = CaptureHandle::new(move || {
                log.camera_stopped.fetch_add(1, Ordering::SeqCst);
                handle.stop()
            });
            Ok(handle.with_end(end))
        })
    }
}

struct Grants;

impl SfuGrantProvider for Grants {
    async fn grant(&self, _request: &GrantRequest) -> Result<GrantReply, SfuGrantError> {
        Ok(GrantReply {
            url: "wss://sfu.example.test".to_owned(),
            jwt: Jwt::new("jwt-for-tests".to_owned()),
        })
    }
}

struct Membership;

impl MembershipPort for Membership {
    async fn send_join(&self) -> Result<(), SendError> {
        Ok(())
    }

    async fn send_leave(&self) -> Result<(), SendError> {
        Ok(())
    }
}

/// Lets the test keep a handle on the fake backend the session owns.
struct SharedMedia(Arc<FakeCallMedia>);

impl CallMediaBackend for SharedMedia {
    fn capabilities(&self) -> CallMediaCaps {
        self.0.capabilities()
    }

    fn connect(&self, sfu: SfuGrant) -> BoxFuture<'_, Result<Box<dyn MediaSession>, ConnectError>> {
        self.0.connect(sfu)
    }
}

/// A call with no screen share behind it: these tests are about the microphone and camera.
#[derive(Default)]
struct NoShare;

#[derive(Debug, thiserror::Error)]
#[error("no screen share in these tests")]
struct NoShareError;

impl ShareState for NoShare {
    type Error = NoShareError;

    fn fill_status(&self, _status: &mut ControlsStatus) {}

    fn set_error(&mut self, _error: Option<String>) {}

    fn set_follow_active_tab(&mut self, _on: bool) {}

    async fn list_sounds(&mut self) {}

    async fn follow_audio(&mut self, _now: Duration) -> bool {
        false
    }
}

// Plain `ready` futures: an `async fn` here would capture the session borrow, which is not `Send`.
impl<M, G, S> ShareControl<M, G, S> for NoShare
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    fn end_if_not_restored(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = ShareChange> + MaybeSend {
        std::future::ready(ShareChange::Unchanged)
    }

    fn end_if_gone(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = ShareChange> + MaybeSend {
        std::future::ready(ShareChange::Unchanged)
    }

    fn start_screen(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = Result<(), NoShareError>> + MaybeSend {
        std::future::ready(Ok(()))
    }

    fn start_camera<C: CameraBackend>(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _cameras: &C,
        _device: &MediaDevice,
    ) -> impl Future<Output = Result<(), NoShareError>> + MaybeSend {
        std::future::ready(Ok(()))
    }

    fn start_sound(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _scope: AudioScope,
    ) -> impl Future<Output = Result<(), NoShareError>> + MaybeSend {
        std::future::ready(Ok(()))
    }

    async fn start_stream(&mut self) -> Result<(), NoShareError> {
        Ok(())
    }

    fn start_stream_if_ready(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = bool> + MaybeSend {
        std::future::ready(false)
    }

    fn set_audio(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _scope: AudioScope,
    ) -> impl Future<Output = Result<(), NoShareError>> + MaybeSend {
        std::future::ready(Ok(()))
    }

    fn stop(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = ()> + MaybeSend {
        std::future::ready(())
    }

    fn leave(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = ()> + MaybeSend {
        std::future::ready(())
    }
}

type Session = CallSession<SharedMedia, Grants, Membership>;
type Controls = CallControls<SpyAudio, SpyCamera, NoShare>;

/// The call and its controls, plus what happened to each request.
struct Harness {
    session: Session,
    controls: Controls,
    errors: Vec<ControlsError<NoShareError>>,
    left: Option<LeaveReport>,
}

/// What the test keeps hold of: the fakes to script and the spy log.
struct Rig {
    log: Arc<Log>,
    media: Arc<FakeCallMedia>,
    audio: Arc<FakeAudioDevices>,
    camera: Arc<FakeCamera>,
}

impl Harness {
    /// Applies one request to the call, keeping its error or leave report.
    async fn send(&mut self, request: CallControlRequest) {
        match self.controls.apply(&mut self.session, request, NOW).await {
            Ok(Some(report)) => self.left = Some(report),
            Ok(None) => {}
            Err(error) => self.errors.push(error),
        }
    }

    fn status(&self) -> ControlsStatus {
        self.controls.status()
    }

    fn published(&self) -> Vec<TrackKind> {
        let mut kinds: Vec<_> = self
            .session
            .published()
            .iter()
            .map(|(kind, _)| *kind)
            .collect();
        kinds.sort_by_key(|kind| format!("{kind:?}"));
        kinds
    }

    fn track_id(&self, kind: TrackKind) -> String {
        self.session
            .published()
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, id)| id.0.clone())
            .expect("track is published")
    }
}

/// A joined call (camera and microphone published) with capture running for both.
async fn joined_call() -> (Harness, Rig) {
    let (mut harness, rig) = call_before_capture().await;
    harness.controls.begin(&mut harness.session).await.unwrap();
    (harness, rig)
}

/// A joined call whose microphone and camera have not started yet.
async fn call_before_capture() -> (Harness, Rig) {
    let log = Arc::new(Log::default());
    let media = Arc::new(FakeCallMedia::default());
    let audio = Arc::new(FakeAudioDevices::default());
    let camera = Arc::new(FakeCamera::default());
    let frames = Arc::clone(&log);
    let audio_sink: AudioFrameSink = Arc::new(move |_frame| {
        frames.audio_frames.fetch_add(1, Ordering::SeqCst);
    });
    let frames = Arc::clone(&log);
    let video_sink: VideoFrameSink = Arc::new(move |_frame| {
        frames.video_frames.fetch_add(1, Ordering::SeqCst);
    });
    let controls = Controls::new(
        SpyAudio {
            fake: Arc::clone(&audio),
            log: Arc::clone(&log),
        },
        SpyCamera {
            fake: Arc::clone(&camera),
            log: Arc::clone(&log),
        },
        audio_sink,
        video_sink,
    );
    let mut session = CallSession::new(
        SharedMedia(Arc::clone(&media)),
        Grants,
        Membership,
        CallSessionConfig {
            grant_request: GrantRequest {
                room_id: "!room:example.test".to_owned(),
                device_id: "DEVICE".to_owned(),
            },
            publish: vec![TrackKind::Camera, TrackKind::Microphone],
            reconnect: ReconnectPolicy::default(),
        },
    );
    session.join(NOW).await.unwrap();
    let harness = Harness {
        session,
        controls,
        errors: Vec::new(),
        left: None,
    };
    (
        harness,
        Rig {
            log,
            media,
            audio,
            camera,
        },
    )
}

#[tokio::test]
async fn a_joined_call_starts_with_microphone_and_camera_live() {
    let (h, rig) = joined_call().await;

    let shown = h.status();
    assert!(shown.microphone_live && shown.camera_live);
    assert_eq!((rig.log.mic_live(), rig.log.camera_live()), (1, 1));
    assert_eq!(h.published(), [TrackKind::Camera, TrackKind::Microphone]);
    assert_eq!(rig.log.audio_frames.load(Ordering::SeqCst), 1);
    assert_eq!(rig.log.video_frames.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn muting_stops_the_microphone_and_its_track_without_ending_the_call() {
    let (mut h, rig) = joined_call().await;

    h.send(CallControlRequest::SetMuted(true)).await;

    assert!(!h.status().microphone_live);
    assert_eq!(rig.log.mic_live(), 0, "the microphone is released");
    assert_eq!(h.published(), [TrackKind::Camera]);
    assert_eq!(h.session.state(), &CallState::Connected);
    assert!(h.status().camera_live, "mute leaves the camera alone");
    assert!(h.errors.is_empty());
}

#[tokio::test]
async fn unmuting_captures_and_publishes_again() {
    let (mut h, rig) = joined_call().await;
    h.send(CallControlRequest::SetMuted(true)).await;

    h.send(CallControlRequest::SetMuted(false)).await;

    assert!(h.status().microphone_live);
    assert_eq!(rig.log.mic_live(), 1);
    assert_eq!(h.published(), [TrackKind::Camera, TrackKind::Microphone]);
    assert_eq!(rig.log.audio_frames.load(Ordering::SeqCst), 2);
}

/// The microphone opened last gives a frame of `level`.
fn give(rig: &Rig, level: f32) {
    let sink = rig.log.mic_sink.lock().unwrap().clone().unwrap();
    sink(AudioFrame {
        sample_rate: 48_000,
        channels: 1,
        data: vec![level; 480],
        timestamp_us: 0,
    });
}

#[tokio::test]
async fn a_microphone_that_gives_only_silence_is_told_until_it_is_muted_or_heard() {
    let (mut h, rig) = joined_call().await;
    let at = Duration::from_secs;
    let sent = rig.log.audio_frames.load(Ordering::SeqCst);
    assert!(!h.controls.check_microphone(false, at(1)));
    give(&rig, 0.0);
    assert!(h.controls.check_microphone(false, at(10)), "it changed");
    assert!(h.status().microphone_silent);
    assert_eq!(rig.log.audio_frames.load(Ordering::SeqCst), sent + 1, "still sent");

    h.send(CallControlRequest::SetMuted(true)).await;
    assert!(!h.status().microphone_silent, "at once");
    h.controls.check_microphone(false, at(11));
    h.send(CallControlRequest::SetMuted(false)).await;
    h.controls.check_microphone(false, at(12));
    give(&rig, 0.0);
    h.controls.check_microphone(false, at(20));
    assert!(h.status().microphone_silent);
    give(&rig, 0.1);
    assert!(h.controls.check_microphone(false, at(21)));
    assert!(!h.status().microphone_silent);
}

#[tokio::test]
async fn silence_behind_other_voice_processing_may_be_its_gate_and_is_not_told() {
    let (mut h, rig) = joined_call().await;
    h.controls.check_microphone(true, Duration::from_secs(1));
    give(&rig, 0.0);
    h.controls.check_microphone(true, Duration::from_secs(10));
    assert!(!h.status().microphone_silent);
}

#[tokio::test]
async fn steady_noise_is_told_while_the_microphone_is_on_and_not_of_music() {
    let (mut h, _rig) = joined_call().await;
    let voice = VoiceControl::default();
    let second = |h: &mut Harness| {
        voice.noise().hear(&[0.05; 960]);
        h.controls.check_noise(&voice)
    };
    for _ in 0..9 {
        assert!(!second(&mut h));
    }
    assert!(second(&mut h), "it changed");
    assert!(h.status().microphone_noisy);

    h.send(CallControlRequest::SetMuted(true)).await;
    assert!(!h.status().microphone_noisy, "at once");
    second(&mut h);
    h.send(CallControlRequest::SetMuted(false)).await;
    assert!(!h.status().microphone_noisy);

    let mut music = MicVoice::default();
    music.stages.encoding = Encoding::Music;
    voice.set(music);
    for _ in 0..20 {
        assert!(!second(&mut h));
    }
}

#[tokio::test]
async fn deafening_mutes_too_and_undoing_it_puts_the_microphone_back() {
    let (mut h, rig) = joined_call().await;

    h.send(CallControlRequest::SetDeafened(true)).await;
    h.send(CallControlRequest::SetDeafened(true)).await;
    assert!(h.status().deafened && h.session.deafened());
    assert!(!h.status().microphone_live);
    assert_eq!(rig.log.mic_live(), 0);

    h.send(CallControlRequest::SetDeafened(false)).await;
    assert!(!h.status().deafened && !h.session.deafened());
    assert!(h.status().microphone_live);
    assert!(h.errors.is_empty());
}

#[tokio::test]
async fn a_microphone_muted_before_deafening_stays_muted_after() {
    let (mut h, _rig) = joined_call().await;
    h.send(CallControlRequest::SetMuted(true)).await;

    h.send(CallControlRequest::SetDeafened(true)).await;
    h.send(CallControlRequest::SetDeafened(false)).await;

    assert!(!h.status().deafened);
    assert!(!h.status().microphone_live);
}

#[tokio::test]
async fn unmuting_while_deafened_hears_everyone_again() {
    let (mut h, _rig) = joined_call().await;
    h.send(CallControlRequest::SetDeafened(true)).await;

    h.send(CallControlRequest::SetMuted(false)).await;

    assert!(h.status().microphone_live);
    assert!(!h.status().deafened && !h.session.deafened());
}

/// A second of talking into the microphone opened last.
fn talk(rig: &Rig) {
    let sink = rig.log.mic_sink.lock().unwrap().clone().unwrap();
    for _ in 0..100 {
        sink(AudioFrame {
            sample_rate: 48_000,
            channels: 1,
            data: vec![0.2; 480],
            timestamp_us: 0,
        });
    }
}

#[tokio::test]
async fn talking_while_muted_is_told_when_asked_for_and_never_sent() {
    let (mut h, rig) = joined_call().await;
    h.controls.overhear(true, false).await;
    assert_eq!(rig.log.mic_live(), 1, "live: nothing to listen for");

    h.send(CallControlRequest::SetMuted(true)).await;
    h.controls.overhear(false, false).await;
    assert_eq!(rig.log.mic_live(), 0, "not asked for");

    let sent = rig.log.audio_frames.load(Ordering::SeqCst);
    assert!(!h.controls.overhear(true, false).await);
    assert_eq!(rig.log.mic_live(), 1);
    talk(&rig);
    assert!(h.controls.overhear(true, false).await, "it changed");
    assert!(h.status().talking_muted && !h.status().microphone_live);
    assert!(!h.controls.overhear(true, false).await, "still told");
    assert_eq!(rig.log.audio_frames.load(Ordering::SeqCst), sent);

    h.send(CallControlRequest::SetMuted(false)).await;
    assert!(!h.status().talking_muted);
    assert_eq!(rig.log.mic_live(), 1, "only the call's own");
}

#[tokio::test]
async fn it_listens_on_the_chosen_microphone_and_not_when_deafened_or_left() {
    let (mut h, rig) = joined_call().await;
    h.send(CallControlRequest::SetMuted(true)).await;
    h.controls.overhear(true, false).await;
    h.send(CallControlRequest::ChangeMicrophone(Some("usb".to_owned())))
        .await;
    h.controls.overhear(true, false).await;
    assert_eq!(rig.log.mic_live(), 1);
    assert_eq!(rig.log.mic_devices().last(), Some(&Some("usb".to_owned())));

    h.send(CallControlRequest::SetDeafened(true)).await;
    h.controls.overhear(true, false).await;
    assert_eq!(rig.log.mic_live(), 0);
    h.send(CallControlRequest::SetDeafened(false)).await;
    h.controls.overhear(true, false).await;
    assert_eq!(rig.log.mic_live(), 1);
    h.send(CallControlRequest::Leave).await;
    assert_eq!(rig.log.mic_live(), 0);
}

#[tokio::test]
async fn a_microphone_that_does_not_open_to_listen_is_tried_once_per_mute() {
    let (mut h, rig) = joined_call().await;
    h.send(CallControlRequest::SetMuted(true)).await;
    rig.audio.capture.set(AudioDeviceError::NotFound {
        device_id: "usb".to_owned(),
    });
    h.controls.overhear(true, false).await;
    h.controls.overhear(true, false).await;
    assert_eq!(rig.log.mic_live(), 0, "not again every second");
    h.send(CallControlRequest::SetMuted(false)).await;
    h.send(CallControlRequest::SetMuted(true)).await;
    h.controls.overhear(true, false).await;
    assert_eq!(rig.log.mic_live(), 1);
}

#[tokio::test]
async fn muting_twice_is_harmless() {
    let (mut h, rig) = joined_call().await;

    h.send(CallControlRequest::SetMuted(true)).await;
    h.send(CallControlRequest::SetMuted(true)).await;

    assert_eq!(rig.log.mic_live(), 0);
    assert_eq!(rig.log.mic_stopped.load(Ordering::SeqCst), 1);
    assert!(h.errors.is_empty());
}

#[tokio::test]
async fn a_transport_that_refuses_the_unpublish_still_stops_the_audio() {
    let (mut h, rig) = joined_call().await;
    rig.media.session.set(SessionError::Closed);

    h.send(CallControlRequest::SetMuted(true)).await;

    assert_eq!(
        rig.log.mic_live(),
        0,
        "audio stops even if the SFU call fails"
    );
    assert!(!h.status().microphone_live);
    assert!(matches!(
        h.errors.as_slice(),
        [ControlsError::Session {
            operation: "unpublish",
            track: TrackKind::Microphone,
            ..
        }]
    ));
}

#[tokio::test]
async fn turning_the_camera_off_and_on_releases_and_reopens_it() {
    let (mut h, rig) = joined_call().await;

    h.send(CallControlRequest::SetCameraOn(false)).await;
    assert!(!h.status().camera_live);
    assert_eq!(rig.log.camera_live(), 0, "the camera is released");
    assert_eq!(h.published(), [TrackKind::Microphone]);
    assert_eq!(h.session.state(), &CallState::Connected);

    h.send(CallControlRequest::SetCameraOn(true)).await;
    assert!(h.status().camera_live);
    assert_eq!(rig.log.camera_live(), 1);
    assert_eq!(h.published(), [TrackKind::Camera, TrackKind::Microphone]);
    assert_eq!(rig.log.video_frames.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_camera_that_will_not_open_leaves_the_call_without_video() {
    let (mut h, rig) = joined_call().await;
    h.send(CallControlRequest::SetCameraOn(false)).await;
    rig.camera.start.set(CameraError::PermissionDenied);

    h.send(CallControlRequest::SetCameraOn(true)).await;

    assert!(!h.status().camera_live);
    assert_eq!(h.published(), [TrackKind::Microphone]);
    assert!(matches!(
        h.errors.as_slice(),
        [ControlsError::Camera {
            source: CameraError::PermissionDenied,
            ..
        }]
    ));
}

#[tokio::test]
async fn a_camera_failure_is_told_until_the_camera_starts_or_is_turned_off() {
    let (mut h, rig) = joined_call().await;
    h.send(CallControlRequest::SetCameraOn(false)).await;
    assert_eq!(h.status().camera_failure, None);

    let no_picture = || CameraError::Backend {
        source: "camera node 109 delivered no frames".into(),
    };
    rig.camera.start.set(no_picture());
    h.send(CallControlRequest::SetCameraOn(true)).await;
    let first = h.status().camera_failure.expect("the failure is told");
    assert_eq!(first.message, MessageId::CameraDidNotStart);

    rig.camera.start.set(no_picture());
    h.send(CallControlRequest::SetCameraOn(true)).await;
    let second = h.status().camera_failure.expect("so is the next");
    assert_eq!(second.message, first.message);
    assert_ne!(second, first, "the same failure again is a new one");

    h.send(CallControlRequest::SetCameraOn(true)).await;
    assert!(h.status().camera_live);
    assert_eq!(h.status().camera_failure, None, "it started");

    rig.camera.start.set(CameraError::Busy {
        device_id: "desk-cam".to_owned(),
    });
    h.send(CallControlRequest::ChangeCamera(Some(
        "desk-cam".to_owned(),
    )))
    .await;
    assert!(h.status().camera_live, "the old camera keeps running");
    assert_eq!(
        h.status().camera_failure.map(|failure| failure.message),
        Some(MessageId::CameraInUse)
    );

    h.send(CallControlRequest::SetCameraOn(false)).await;
    assert_eq!(h.status().camera_failure, None, "it was turned off");
}

impl Harness {
    /// One second of the call's clock, as far as the camera goes.
    async fn tick(&mut self) -> bool {
        self.controls.reopen_lost_camera(&mut self.session).await
    }
}

impl Rig {
    fn take_camera_away(&self) {
        self.log.camera_end.lock().unwrap().signal();
    }

    fn refuse_camera(&self) {
        self.camera.start.set(CameraError::Busy {
            device_id: "fake-cam".to_owned(),
        });
    }
}

#[tokio::test]
async fn a_camera_taken_away_is_reopened_and_sent_again() {
    let (mut h, rig) = joined_call().await;
    assert!(!h.tick().await, "a running camera is left alone");
    let before = h.track_id(TrackKind::Camera);

    rig.take_camera_away();
    rig.refuse_camera();
    h.tick().await;
    assert_eq!(rig.log.camera_live(), 0, "the dead one is let go");
    assert!(h.status().camera_live, "it is still meant to be on");

    assert!(h.tick().await);
    assert_eq!(rig.log.camera_live(), 1);
    assert!(h.status().camera_live);
    assert_eq!(h.status().camera_failure, None);
    assert_ne!(h.track_id(TrackKind::Camera), before, "republished");

    assert!(!h.tick().await, "it is reopened once");
    assert_eq!(rig.log.camera_live(), 1);
}

#[tokio::test]
async fn a_camera_that_does_not_come_back_is_told() {
    let (mut h, rig) = joined_call().await;
    rig.take_camera_away();

    let mut ticks = 0;
    while h.status().camera_live {
        assert!(ticks < 30, "it must give up");
        rig.refuse_camera();
        h.tick().await;
        ticks += 1;
    }

    assert!(ticks > 1, "one refusal is not the end");
    assert_eq!(
        h.status().camera_failure.map(|failure| failure.message),
        Some(MessageId::CameraInUse)
    );
    assert_eq!(h.published(), [TrackKind::Microphone]);
}

#[tokio::test]
async fn a_camera_no_longer_allowed_is_not_tried_again() {
    let (mut h, rig) = joined_call().await;
    rig.take_camera_away();
    rig.camera.start.set(CameraError::PermissionDenied);

    assert!(h.tick().await);

    assert!(!h.status().camera_live);
    assert_eq!(
        h.status().camera_failure.map(|failure| failure.message),
        Some(MessageId::CameraNotAllowed)
    );
}

#[tokio::test]
async fn a_lost_camera_turned_off_stays_off() {
    let (mut h, rig) = joined_call().await;
    rig.take_camera_away();
    rig.refuse_camera();
    h.tick().await;

    h.send(CallControlRequest::SetCameraOn(false)).await;

    assert!(!h.tick().await);
    assert!(!h.status().camera_live);
    assert_eq!(rig.log.camera_live(), 0);
}

#[tokio::test]
async fn a_camera_that_fails_as_the_call_starts_is_told() {
    let (mut h, rig) = call_before_capture().await;
    rig.camera.start.set(CameraError::PermissionDenied);

    let begun = h.controls.begin(&mut h.session).await;

    assert!(matches!(begun, Err(ControlsError::Camera { .. })));
    assert!(h.status().microphone_live && !h.status().camera_live);
    assert_eq!(
        h.status().camera_failure.map(|failure| failure.message),
        Some(MessageId::CameraNotAllowed)
    );
}

#[tokio::test]
async fn a_microphone_failure_is_told_until_the_microphone_starts_or_is_turned_off() {
    let (mut h, rig) = joined_call().await;
    h.send(CallControlRequest::SetMuted(true)).await;
    assert_eq!(h.status().microphone_failure, None);

    rig.audio.capture.set(AudioDeviceError::Backend {
        source: "microphone node stalled".into(),
    });
    h.send(CallControlRequest::SetMuted(false)).await;
    assert!(!h.status().microphone_live);
    let first = h.status().microphone_failure.expect("the failure is told");
    assert_eq!(first.message, MessageId::MicrophoneDidNotStart);

    h.send(CallControlRequest::SetMuted(false)).await;
    assert!(h.status().microphone_live);
    assert_eq!(h.status().microphone_failure, None, "it started");

    rig.audio.capture.set(AudioDeviceError::Busy {
        device_id: "desk-mic".to_owned(),
    });
    h.send(CallControlRequest::ChangeMicrophone(Some(
        "desk-mic".to_owned(),
    )))
    .await;
    assert!(h.status().microphone_live, "the old microphone keeps running");
    assert_eq!(
        h.status().microphone_failure.map(|failure| failure.message),
        Some(MessageId::MicrophoneInUse)
    );

    h.send(CallControlRequest::SetDeafened(true)).await;
    assert_eq!(h.status().microphone_failure, None, "it was deafened");

    rig.audio.capture.set(AudioDeviceError::PermissionDenied);
    h.send(CallControlRequest::SetDeafened(false)).await;
    assert_eq!(
        h.status().microphone_failure.map(|failure| failure.message),
        Some(MessageId::MicrophoneNotAllowed)
    );

    h.send(CallControlRequest::SetMuted(true)).await;
    assert_eq!(h.status().microphone_failure, None, "it was muted");
}

#[tokio::test]
async fn a_microphone_that_fails_as_the_call_starts_is_told() {
    let (mut h, rig) = call_before_capture().await;
    rig.audio.capture.set(AudioDeviceError::PermissionDenied);

    let begun = h.controls.begin(&mut h.session).await;

    assert!(matches!(begun, Err(ControlsError::Microphone { .. })));
    assert!(!h.status().microphone_live);
    assert_eq!(
        h.status().microphone_failure.map(|failure| failure.message),
        Some(MessageId::MicrophoneNotAllowed)
    );
}

#[tokio::test]
async fn a_refused_chosen_microphone_is_asked_once_and_stays_chosen() {
    let (mut harness, rig) = call_before_capture().await;
    harness.controls = harness
        .controls
        .with_devices(Some("usb".to_owned()), None);
    rig.audio.capture.set(AudioDeviceError::PermissionDenied);

    let begun = harness.controls.begin(&mut harness.session).await;

    assert!(matches!(begun, Err(ControlsError::Microphone { .. })));
    assert!(rig.log.mic_devices().is_empty(), "no second try opened a microphone");
    assert_eq!(harness.status().microphone_device, Some("usb".to_owned()));
}

#[tokio::test]
async fn a_call_starts_on_the_devices_it_is_given() {
    let (mut harness, rig) = call_before_capture().await;
    harness.controls = harness
        .controls
        .with_devices(Some("usb".to_owned()), Some("webcam".to_owned()));
    harness.controls.begin(&mut harness.session).await.unwrap();
    assert_eq!(rig.log.mic_devices(), [Some("usb".to_owned())]);
    assert_eq!(rig.log.camera_devices(), [Some("webcam".to_owned())]);
}

/// They were picked in an earlier call, and may be unplugged since.
#[tokio::test]
async fn a_given_device_that_does_not_open_gives_way_to_the_default() {
    let (mut harness, rig) = call_before_capture().await;
    harness.controls = harness
        .controls
        .with_devices(Some("usb".to_owned()), Some("webcam".to_owned()));
    rig.audio.capture.set(AudioDeviceError::NotFound {
        device_id: "usb".to_owned(),
    });
    rig.camera.start.set(CameraError::NotFound {
        device_id: "webcam".to_owned(),
    });
    harness.controls.begin(&mut harness.session).await.unwrap();
    assert_eq!(rig.log.mic_devices(), [None]);
    assert_eq!(rig.log.camera_devices(), [None]);
    let status = harness.status();
    assert_eq!((status.microphone_device, status.camera_device), (None, None));
    assert!(status.camera_failure.is_none());
}

#[tokio::test]
async fn changing_the_microphone_switches_capture_and_republishes() {
    let (mut h, rig) = joined_call().await;
    let before = h.track_id(TrackKind::Microphone);

    h.send(CallControlRequest::ChangeMicrophone(Some(
        "usb-mic".to_owned(),
    )))
    .await;

    assert_eq!(rig.log.mic_devices(), [None, Some("usb-mic".to_owned())]);
    assert_eq!(rig.log.mic_live(), 1, "the old capture is stopped");
    assert_eq!(h.status().microphone_device.as_deref(), Some("usb-mic"));
    assert!(h.status().microphone_live);
    assert_ne!(h.track_id(TrackKind::Microphone), before, "republished");
    assert_eq!(h.published().len(), 2, "one track per kind");
    assert!(h.errors.is_empty());
}

#[tokio::test]
async fn changing_the_camera_switches_capture_and_republishes() {
    let (mut h, rig) = joined_call().await;
    let before = h.track_id(TrackKind::Camera);

    h.send(CallControlRequest::ChangeCamera(Some("usb-cam".to_owned())))
        .await;

    assert_eq!(rig.log.camera_devices(), [None, Some("usb-cam".to_owned())]);
    assert_eq!(rig.log.camera_live(), 1);
    assert_eq!(h.status().camera_device.as_deref(), Some("usb-cam"));
    assert_ne!(h.track_id(TrackKind::Camera), before);
    assert_eq!(h.published().len(), 2);
}

#[tokio::test]
async fn a_device_that_will_not_open_keeps_the_old_one_running() {
    let (mut h, rig) = joined_call().await;
    let before = h.track_id(TrackKind::Microphone);
    rig.audio.capture.set(AudioDeviceError::NotFound {
        device_id: "gone".to_owned(),
    });

    h.send(CallControlRequest::ChangeMicrophone(Some(
        "gone".to_owned(),
    )))
    .await;

    assert_eq!(rig.log.mic_live(), 1, "the old microphone still captures");
    assert!(h.status().microphone_live);
    assert_eq!(h.status().microphone_device, None);
    assert_eq!(h.track_id(TrackKind::Microphone), before);
    assert!(matches!(
        h.errors.as_slice(),
        [ControlsError::Microphone {
            source: AudioDeviceError::NotFound { .. },
            ..
        }]
    ));
}

#[tokio::test]
async fn a_device_chosen_while_muted_is_used_on_unmute() {
    let (mut h, rig) = joined_call().await;
    h.send(CallControlRequest::SetMuted(true)).await;

    h.send(CallControlRequest::ChangeMicrophone(Some(
        "usb-mic".to_owned(),
    )))
    .await;
    assert_eq!(rig.log.mic_live(), 0, "choosing a device does not unmute");
    assert_eq!(h.status().microphone_device.as_deref(), Some("usb-mic"));

    h.send(CallControlRequest::SetMuted(false)).await;
    assert_eq!(rig.log.mic_devices(), [None, Some("usb-mic".to_owned())]);
    assert!(h.status().microphone_live);
}

#[tokio::test]
async fn leaving_releases_both_devices_and_ends_the_call() {
    let (mut h, rig) = joined_call().await;

    h.send(CallControlRequest::Leave).await;

    assert_eq!(h.session.state(), &CallState::Idle);
    assert_eq!((rig.log.mic_live(), rig.log.camera_live()), (0, 0));
    assert_eq!(h.status(), ControlsStatus::default());
    assert!(h.session.published().is_empty());
    let report = h.left.as_ref().expect("leave reported");
    assert!(report.failures.is_empty(), "{:?}", report.failures);
}

#[tokio::test]
async fn leaving_with_the_microphone_muted_still_releases_the_camera() {
    let (mut h, rig) = joined_call().await;
    h.send(CallControlRequest::SetMuted(true)).await;

    h.send(CallControlRequest::Leave).await;

    assert_eq!((rig.log.mic_live(), rig.log.camera_live()), (0, 0));
    assert_eq!(h.session.state(), &CallState::Idle);
}

#[tokio::test]
async fn leaving_twice_reports_the_second_as_an_error_and_keeps_devices_released() {
    let (mut h, rig) = joined_call().await;
    h.send(CallControlRequest::Leave).await;

    h.send(CallControlRequest::Leave).await;

    assert!(matches!(h.errors.as_slice(), [ControlsError::Leave(_)]));
    assert_eq!((rig.log.mic_live(), rig.log.camera_live()), (0, 0));
}

fn ids(devices: &[MediaDevice]) -> Vec<&str> {
    devices.iter().map(|device| device.id.as_str()).collect()
}

#[tokio::test]
async fn listing_devices_shows_the_microphones_and_cameras_to_pick_from() {
    let (mut h, _rig) = joined_call().await;
    assert!(h.status().microphones.is_empty(), "not listed until asked");

    h.send(CallControlRequest::ListDevices).await;

    assert_eq!(ids(&h.status().microphones), ["fake-mic"]);
    assert_eq!(ids(&h.status().cameras), ["fake-cam"]);
    assert!(h.errors.is_empty());
}

#[tokio::test]
async fn a_list_that_is_refused_leaves_only_that_kind_empty_and_the_call_up() {
    let (mut h, rig) = joined_call().await;
    rig.audio.list.set(AudioDeviceError::PermissionDenied);

    h.send(CallControlRequest::ListDevices).await;

    assert!(h.status().microphones.is_empty());
    assert_eq!(ids(&h.status().cameras), ["fake-cam"]);
    assert!(h.status().microphone_live, "the running capture is kept");
    assert_eq!(h.session.state(), &CallState::Connected);
}
