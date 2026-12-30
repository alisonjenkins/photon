//! Sharing the sound of an application with no picture (spec 021 B45): only the share's audio
//! track goes into the call, what goes out is said first, and there is one share at a time.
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
use photon_native::share::control::ScreenBackends;
use photon_native::share::control::ShareControlsExt as _;
use photon_native::share::control::ShareError;
use photon_platform::AudioFrameSink;
use photon_platform::AudioScope;
use photon_platform::BoxFuture;
use photon_platform::CaptureHandle;
use photon_platform::ShareAudioBackend;
use photon_platform::ShareAudioCaps;
use photon_platform::ShareAudioError;
use photon_platform::ShareSource;
use photon_platform::StreamActivity;
use photon_platform::VideoFrameSink;
use photon_platform::call_media::TrackKind;
use photon_platform::fake::FakeAudioDevices;
use photon_platform::fake::FakeCallMedia;
use photon_platform::fake::FakeCamera;
use photon_platform::fake::FakeScreenCapture;
use photon_platform::fake::FakeShareAudio;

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

fn app(name: &str) -> AudioScope {
    AudioScope::Application {
        name: name.to_owned(),
        stream: Some(name.to_owned()),
    }
}

/// Two applications play. Records every capture it starts.
#[derive(Default)]
struct TwoApps {
    inner: FakeShareAudio,
    started: Mutex<Vec<AudioScope>>,
}

impl ShareAudioBackend for TwoApps {
    fn capabilities(&self) -> ShareAudioCaps {
        self.inner.capabilities()
    }

    fn scope_for(&self, _source: &ShareSource) -> AudioScope {
        AudioScope::NoAudio
    }

    fn offers_sound_alone(&self) -> bool {
        true
    }

    fn sounds(&self) -> Vec<StreamActivity> {
        ["Player", "Browser"]
            .map(|name| StreamActivity {
                scope: app(name),
                application: name.to_owned(),
                playing: true,
            })
            .to_vec()
    }

    fn start(
        &self,
        scope: AudioScope,
        sink: AudioFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, ShareAudioError>> {
        self.started.lock().unwrap().push(scope.clone());
        self.inner.start(scope, sink)
    }
}

struct Rig {
    session: CallSession<FakeCallMedia, Grants, Membership>,
    controls: CallControls<FakeAudioDevices, FakeCamera>,
    apps: Arc<TwoApps>,
}

impl Rig {
    /// A call that is up, with the sounds looked up.
    async fn new() -> Self {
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
        let apps = Arc::new(TwoApps::default());
        let audio: Arc<dyn ShareAudioBackend> = apps.clone();
        let audio_sink: AudioFrameSink = Arc::new(|_frame| {});
        let video_sink: VideoFrameSink = Arc::new(|_frame| {});
        let controls = CallControls::new(
            FakeAudioDevices::default(),
            FakeCamera::default(),
            Arc::clone(&audio_sink),
            Arc::clone(&video_sink),
        )
        .with_screen_sinks(video_sink, audio_sink)
        .with_screen_backends(ScreenBackends {
            capture: Arc::new(FakeScreenCapture::default()),
            audio,
        });
        session.join(Duration::ZERO).await.unwrap();
        let mut rig = Self {
            session,
            controls,
            apps,
        };
        rig.ask(CallControlRequest::ListShareSounds).await.unwrap();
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

    fn published(&self) -> Vec<TrackKind> {
        self.session
            .published()
            .iter()
            .map(|(kind, _)| *kind)
            .collect()
    }

    fn started(&self) -> Vec<AudioScope> {
        self.apps.started.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn only_the_sound_goes_out_until_it_is_stopped() {
    let mut rig = Rig::new().await;
    let found = rig.controls.status().share_sounds.unwrap();
    assert_eq!(found.len(), 2);

    rig.ask(CallControlRequest::StartSoundShare(app("Player")))
        .await
        .unwrap();
    assert_eq!(rig.published(), [TrackKind::ScreenAudio]);
    let status = rig.controls.status();
    assert!(status.screen_live);
    assert_eq!(status.screen_indicator, Some(ShareIndicator::for_sound(app("Player"))));

    rig.ask(CallControlRequest::StopScreenShare).await.unwrap();
    assert!(rig.published().is_empty());
    let status = rig.controls.status();
    assert!(!status.screen_live);
    assert_eq!(status.screen_indicator, None);
}

/// The other application takes over the same track, so nobody has to ask to listen again.
#[tokio::test]
async fn the_sound_changes_to_another_application() {
    let mut rig = Rig::new().await;
    rig.ask(CallControlRequest::StartSoundShare(app("Player")))
        .await
        .unwrap();
    assert_eq!(
        rig.controls.status().screen_audio_choices,
        [app("Player"), app("Browser")],
        "no sound at all is not a choice: that is stopping"
    );
    let track = rig.session.published().to_vec();

    rig.ask(CallControlRequest::SetShareAudio(app("Browser")))
        .await
        .unwrap();
    assert_eq!(rig.started(), [app("Player"), app("Browser")]);
    assert_eq!(rig.session.published(), track);
    assert_eq!(
        rig.controls.status().screen_indicator,
        Some(ShareIndicator::for_sound(app("Browser")))
    );
}

#[tokio::test]
async fn a_sound_that_cannot_be_captured_shares_nothing_and_says_so() {
    let mut rig = Rig::new().await;
    rig.apps.inner.start.set(ShareAudioError::PermissionDenied);

    let asked = rig
        .ask(CallControlRequest::StartSoundShare(app("Player")))
        .await;

    assert!(matches!(
        asked,
        Err(ControlsError::Share(ShareError::Sound(_)))
    ));
    assert!(rig.published().is_empty());
    let status = rig.controls.status();
    assert!(!status.screen_live);
    assert_eq!(status.screen_indicator, None);
    assert!(status.screen_error.is_some());
}

/// A sound that was not found is refused, and a second share waits for the first to stop.
#[tokio::test]
async fn an_unknown_sound_is_refused_and_one_share_goes_out_at_a_time() {
    let mut rig = Rig::new().await;
    let asked = rig
        .ask(CallControlRequest::StartSoundShare(app("Elsewhere")))
        .await;
    assert!(matches!(
        asked,
        Err(ControlsError::Share(ShareError::ShareAudioNotOffered { .. }))
    ));

    rig.ask(CallControlRequest::StartSoundShare(app("Player")))
        .await
        .unwrap();
    rig.ask(CallControlRequest::StartScreenShare).await.unwrap();
    rig.ask(CallControlRequest::StartSoundShare(app("Browser")))
        .await
        .unwrap();
    assert_eq!(rig.published(), [TrackKind::ScreenAudio]);
    assert_eq!(rig.started(), [app("Player")]);
}
