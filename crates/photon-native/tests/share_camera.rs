//! Sharing a second camera beside the user's own (spec 021 B46): it goes out as the screen
//! track with no audio, the user is told which camera, and there is one share at a time.
//! Headless over the platform fakes.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, reason = "a test that cannot set up should stop")]

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use photon_core::call::controls::CallControlRequest;
use photon_core::call::controls::ControlsError;
use photon_core::call::indicator::ShareIndicator;
use photon_core::call::session::CallSession;
use photon_core::call::session::CallSessionConfig;
use photon_core::call::session::MembershipPort;
use photon_core::call::state::ReconnectPolicy;
use photon_matrixrtc::membership_send::SendError;
use photon_matrixrtc::sfu_grant::GrantRequest;
use photon_matrixrtc::sfu_grant::Jwt;
use photon_matrixrtc::sfu_grant::SfuGrant;
use photon_matrixrtc::sfu_grant::SfuGrantError;
use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_native::share::control::CallControls;
use photon_native::share::control::ShareControlsExt as _;
use photon_native::share::control::ShareError;
use photon_platform::AudioFrameSink;
use photon_platform::BoxFuture;
use photon_platform::CaptureHandle;
use photon_platform::VideoFrameSink;
use photon_platform::call_media::TrackKind;
use photon_platform::devices::CameraBackend;
use photon_platform::devices::CameraCaps;
use photon_platform::devices::CameraError;
use photon_platform::fake::FakeAudioDevices;
use photon_platform::fake::FakeCallMedia;
use photon_types::MediaDevice;
use photon_types::MediaDeviceKind;

struct Grants;

impl SfuGrantProvider for Grants {
    async fn grant(&self, _request: &GrantRequest) -> Result<SfuGrant, SfuGrantError> {
        Ok(SfuGrant {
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

/// Two cameras. Records every one it opens, and refuses them all when told to.
#[derive(Debug, Default)]
struct TwoCameras {
    opened: Arc<Mutex<Vec<Option<String>>>>,
    refuses: bool,
}

impl CameraBackend for TwoCameras {
    fn capabilities(&self) -> CameraCaps {
        CameraCaps { available: true }
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, CameraError>> {
        let cameras = ["face", "desk"].map(|id| MediaDevice {
            id: id.to_owned(),
            label: format!("The {id} camera"),
            kind: MediaDeviceKind::VideoInput,
        });
        Box::pin(async move { Ok(cameras.to_vec()) })
    }

    fn start(
        &self,
        device_id: Option<String>,
        _sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, CameraError>> {
        self.opened.lock().unwrap().push(device_id);
        let refuses = self.refuses;
        Box::pin(async move {
            if refuses {
                return Err(CameraError::PermissionDenied);
            }
            Ok(CaptureHandle::new(|| Ok(())))
        })
    }
}

struct Rig {
    session: CallSession<FakeCallMedia, Grants, Membership>,
    controls: CallControls<FakeAudioDevices, TwoCameras>,
    opened: Arc<Mutex<Vec<Option<String>>>>,
}

impl Rig {
    /// A call that is up, with the cameras looked up.
    async fn new(refuses: bool) -> Self {
        let mut session = CallSession::new(
            FakeCallMedia::default(),
            Grants,
            Membership,
            CallSessionConfig {
                grant_request: GrantRequest {
                    room_id: "!room:example.test".to_owned(),
                    device_id: "DEVICE".to_owned(),
                },
                publish: vec![],
                reconnect: ReconnectPolicy::default(),
            },
        );
        let audio_sink: AudioFrameSink = Arc::new(|_frame| {});
        let video_sink: VideoFrameSink = Arc::new(|_frame| {});
        let opened = Arc::default();
        let cameras = TwoCameras {
            opened: Arc::clone(&opened),
            refuses,
        };
        let controls = CallControls::new(
            FakeAudioDevices::default(),
            cameras,
            Arc::clone(&audio_sink),
            Arc::clone(&video_sink),
        )
        .with_screen_sinks(video_sink, audio_sink);
        session.join(Duration::ZERO).await.unwrap();
        let mut rig = Self {
            session,
            controls,
            opened,
        };
        rig.ask(CallControlRequest::ListDevices).await.unwrap();
        rig
    }

    #[allow(
        clippy::result_large_err,
        reason = "the error the call controls return"
    )]
    async fn ask(&mut self, request: CallControlRequest) -> Result<(), ControlsError<ShareError>> {
        self.controls
            .apply(&mut self.session, request, Duration::ZERO)
            .await
            .map(|_| ())
    }

    #[allow(
        clippy::result_large_err,
        reason = "the error the call controls return"
    )]
    async fn share(&mut self, id: &str) -> Result<(), ControlsError<ShareError>> {
        self.ask(CallControlRequest::StartCameraShare(id.to_owned())).await
    }

    fn published(&self) -> Vec<TrackKind> {
        self.session
            .published()
            .iter()
            .map(|(kind, _)| *kind)
            .collect()
    }

    fn opened(&self) -> Vec<Option<String>> {
        self.opened.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn a_second_camera_goes_out_beside_the_first_until_it_is_stopped() {
    let mut rig = Rig::new(false).await;
    rig.ask(CallControlRequest::SetCameraOn(true)).await.unwrap();
    rig.share("desk").await.unwrap();
    assert_eq!(rig.opened(), [None, Some("desk".to_owned())]);
    assert_eq!(rig.published(), [TrackKind::Camera, TrackKind::Screen]);
    let status = rig.controls.status();
    assert!(status.screen_live && status.camera_live);
    assert_eq!(
        status.screen_indicator,
        Some(ShareIndicator::for_camera("The desk camera"))
    );
    assert!(status.screen_audio_choices.is_empty(), "a camera has no audio to pick");

    rig.ask(CallControlRequest::StopScreenShare).await.unwrap();
    assert_eq!(rig.published(), [TrackKind::Camera]);
    let status = rig.controls.status();
    assert!(!status.screen_live && status.camera_live);
    assert_eq!(status.screen_indicator, None);
}

#[tokio::test]
async fn a_camera_that_does_not_open_shares_nothing_and_says_so() {
    let mut rig = Rig::new(true).await;
    let asked = rig.share("desk").await;
    assert!(matches!(
        asked,
        Err(ControlsError::Share(ShareError::Camera(CameraError::PermissionDenied)))
    ));
    assert!(rig.published().is_empty());
    let status = rig.controls.status();
    assert!(!status.screen_live);
    assert_eq!(status.screen_indicator, None);
    assert!(status.screen_error.is_some());
}

#[tokio::test]
async fn one_share_goes_out_at_a_time_and_an_unknown_camera_not_at_all() {
    let mut rig = Rig::new(false).await;
    rig.share("elsewhere").await.unwrap();
    assert!(rig.opened().is_empty());
    rig.share("desk").await.unwrap();
    rig.share("face").await.unwrap();
    assert_eq!(rig.opened(), [Some("desk".to_owned())]);
}
